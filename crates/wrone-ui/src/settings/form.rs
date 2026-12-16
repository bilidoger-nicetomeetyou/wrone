//! Pure settings-draft model shared by the GTK page and the unit tests.
//!
//! The widgets only move strings and switches in and out of this structure;
//! parsing, validation and persistence stay in ordinary Rust so they can be
//! tested without a display server or GTK development headers.

use std::path::Path;

use wrone_foundation::config::WroneConfig;
use wrone_foundation::contracts::{AsrQuality, TtsQuality};
use wrone_foundation::i18n::{gettext, gettext_args};
use wrone_foundation::ipc::{Request, Response};
use wrone_foundation::{Result, WroneError};

use crate::tray::ipc::TrayIpc;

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

/// Settings groups in display order. Kept here so the headless test can assert
/// the page never regains a Hotkeys group.
pub const SETTINGS_GROUPS: [&str; 7] = [
    "Audio",
    "Recognition",
    "Text to speech",
    "Local polish",
    "Privacy",
    "Dictation",
    "Configuration",
];

/// Translated title for a settings group. The constants above stay as stable
/// English msgids so headless tests and evidence markers keep working.
pub fn settings_group_label(index: usize) -> String {
    SETTINGS_GROUPS
        .get(index)
        .map(|group| gettext(group))
        .unwrap_or_default()
}

pub fn asr_quality_labels() -> Vec<String> {
    ASR_QUALITY_LABELS
        .iter()
        .map(|label| gettext(label))
        .collect()
}

pub fn tts_quality_labels() -> Vec<String> {
    TTS_QUALITY_LABELS
        .iter()
        .map(|label| gettext(label))
        .collect()
}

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
    pub log_transcripts: bool,
    pub retain_history: bool,
    pub history_limit: String,
    pub continuous_apps: String,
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
            log_transcripts: config.privacy.log_transcripts,
            retain_history: config.privacy.retain_history,
            history_limit: config.privacy.history_limit.to_string(),
            continuous_apps: config.ime.continuous_apps.join(", "),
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
        config.privacy.log_transcripts = self.log_transcripts;
        config.privacy.retain_history = self.retain_history;
        config.privacy.history_limit = parse_usize("privacy.history_limit", &self.history_limit)?;
        config.ime.continuous_apps = parse_app_list(&self.continuous_apps);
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

    /// Save through the daemon so hot fields take effect immediately and the
    /// window can report the real outcome (ADR-015).
    ///
    /// Direct file writes happen only when the daemon socket does not exist,
    /// and the result says so explicitly. A socket that exists but fails to
    /// answer is an error: writing the file behind a live daemon would race
    /// with its next update and could show a false success.
    pub fn save_with_daemon(
        &self,
        config_path: &Path,
        socket_path: Option<&Path>,
    ) -> Result<SaveOutcome> {
        let config = self.to_config()?;
        let Some(socket_path) = socket_path.filter(|path| path.exists()) else {
            config.save(config_path)?;
            return Ok(SaveOutcome::Offline { config });
        };

        match request_config(socket_path, config.clone())? {
            Response::ConfigApplied {
                applied,
                restart_required,
                notices,
            } => Ok(SaveOutcome::Applied {
                config,
                applied,
                restart_required,
                notices,
            }),
            Response::Error { code, message } => Err(match code.as_str() {
                "busy" => WroneError::Busy(message),
                "tts" => WroneError::Tts(message),
                "unsupported" => WroneError::Unsupported(message),
                _ => WroneError::Config(message),
            }),
            other => {
                let response = format!("{other:?}");
                Err(WroneError::Ipc(gettext_args(
                    "unexpected response to SetConfig: {response}",
                    &[("response", &response)],
                )))
            }
        }
    }
}

/// Truthful result of a settings save. The UI must render these variants
/// directly; none of them may be described as "already applied" when the
/// daemon asked for a restart.
#[derive(Debug, Clone, PartialEq)]
pub enum SaveOutcome {
    Applied {
        /// The complete configuration the daemon persisted.
        config: WroneConfig,
        /// Fields that are effective immediately.
        applied: Vec<String>,
        /// Fields that were persisted but need a daemon restart.
        restart_required: Vec<String>,
        /// Visible policy notices such as an `auto` TTS downgrade (F-13).
        notices: Vec<String>,
    },
    /// No daemon socket was present, so the window wrote the file directly.
    Offline { config: WroneConfig },
}

impl SaveOutcome {
    pub fn config(&self) -> &WroneConfig {
        match self {
            Self::Applied { config, .. } | Self::Offline { config } => config,
        }
    }

    /// One-line text for the toast/status area. Restart-required fields are
    /// never presented as active.
    pub fn summary(&self) -> String {
        match self {
            Self::Applied {
                applied,
                restart_required,
                notices,
                ..
            } => {
                let mut parts = Vec::new();
                if !applied.is_empty() {
                    let fields = applied.join(", ");
                    parts.push(gettext_args(
                        "Applied now: {fields}.",
                        &[("fields", &fields)],
                    ));
                }
                if !restart_required.is_empty() {
                    let fields = restart_required.join(", ");
                    parts.push(gettext_args(
                        "Saved for the next start: {fields}. Restart Wrone to apply.",
                        &[("fields", &fields)],
                    ));
                }
                if applied.is_empty() && restart_required.is_empty() {
                    parts.push(gettext("Saved; no settings changed."));
                }
                for notice in notices {
                    parts.push(gettext_args("Note: {notice}", &[("notice", notice)]));
                }
                parts.join(" ")
            }
            Self::Offline { .. } => gettext(
                "Saved. The Wrone daemon is not running, so changes take effect the next time it starts.",
            ),
        }
    }
}

fn request_config(socket_path: &Path, config: WroneConfig) -> Result<Response> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|err| {
            let err = err.to_string();
            WroneError::Ipc(gettext_args(
                "cannot start the IPC runtime: {err}",
                &[("err", &err)],
            ))
        })?;
    runtime.block_on(async {
        TrayIpc::new(socket_path)
            .request_once(Request::SetConfig {
                config: Box::new(config),
            })
            .await
            .map_err(|err| WroneError::Ipc(err.to_string()))
    })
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

/// Split the app allowlist on commas and newlines, trim each entry, drop
/// blanks and keep the first occurrence of a duplicate.
fn parse_app_list(value: &str) -> Vec<String> {
    let mut apps = Vec::new();
    for raw in value.split([',', '\n']) {
        let app = raw.trim();
        if app.is_empty() || apps.iter().any(|existing| existing == app) {
            continue;
        }
        apps.push(app.to_string());
    }
    apps
}

fn parse_number_error(msgid: &str, field: &str, raw: &str) -> WroneError {
    let quoted = format!("{raw:?}");
    WroneError::Config(gettext_args(msgid, &[("field", field), ("raw", &quoted)]))
}

fn parse_u32(field: &str, raw: &str) -> Result<u32> {
    raw.trim()
        .parse::<u32>()
        .map_err(|_| parse_number_error("{field} must be a whole number, got {raw}", field, raw))
}

fn parse_u16(field: &str, raw: &str) -> Result<u16> {
    raw.trim()
        .parse::<u16>()
        .map_err(|_| parse_number_error("{field} must be a whole number, got {raw}", field, raw))
}

fn parse_usize(field: &str, raw: &str) -> Result<usize> {
    raw.trim()
        .parse::<usize>()
        .map_err(|_| parse_number_error("{field} must be a whole number, got {raw}", field, raw))
}

fn parse_f32(field: &str, raw: &str) -> Result<f32> {
    raw.trim()
        .parse::<f32>()
        .map_err(|_| parse_number_error("{field} must be a number, got {raw}", field, raw))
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
        draft.log_transcripts = true;
        draft.retain_history = false;
        draft.history_limit = "25".into();
        draft.continuous_apps = "firefox, thunderbird\norg.gnome.TextEditor".into();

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
        assert!(updated.privacy.log_transcripts);
        assert!(!updated.privacy.retain_history);
        assert_eq!(updated.privacy.history_limit, 25);
        assert_eq!(
            updated.ime.continuous_apps,
            vec!["firefox", "thunderbird", "org.gnome.TextEditor"]
        );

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

        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("[hotkeys]"), "hotkeys must not be written");
        assert!(!text.contains("toggle_dictation"), "{text}");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn settings_groups_include_dictation_and_have_no_hotkeys_group() {
        assert_eq!(SETTINGS_GROUPS.len(), 7);
        assert!(SETTINGS_GROUPS.contains(&"Dictation"));
        assert!(
            !SETTINGS_GROUPS
                .iter()
                .any(|group| group.eq_ignore_ascii_case("hotkeys")),
            "{SETTINGS_GROUPS:?}"
        );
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

    fn serve_once(
        socket: &Path,
        respond: impl FnOnce(Request) -> Response + Send + 'static,
    ) -> std::thread::JoinHandle<Request> {
        use std::io::{BufRead, BufReader, Write};

        let listener = std::os::unix::net::UnixListener::bind(socket).unwrap();
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let envelope = wrone_foundation::ipc::decode_line(line.trim_end()).unwrap();
            let wrone_foundation::ipc::Packet::Request { id, request } = envelope.packet else {
                panic!("expected a request");
            };
            let response = respond(request.clone());
            let mut writer = stream;
            writer
                .write_all(
                    wrone_foundation::ipc::encode_line(&wrone_foundation::ipc::Envelope::response(
                        id, response,
                    ))
                    .unwrap()
                    .as_bytes(),
                )
                .unwrap();
            writer.flush().unwrap();
            request
        })
    }

    #[test]
    fn save_with_daemon_writes_directly_only_when_the_socket_is_absent() {
        let dir = tempfile::tempdir().unwrap();
        let config_path = dir.path().join("config.toml");
        let socket = dir.path().join("missing.sock");
        let mut draft = SettingsDraft::from_config(&config_with_hidden_fields());
        draft.tts_speed = "1.25".into();

        let outcome = draft.save_with_daemon(&config_path, Some(&socket)).unwrap();

        assert!(
            matches!(outcome, SaveOutcome::Offline { .. }),
            "{outcome:?}"
        );
        assert!(
            outcome.summary().contains("daemon is not running"),
            "{}",
            outcome.summary()
        );
        let saved = WroneConfig::load(&config_path).unwrap();
        assert!((saved.tts.speed - 1.25).abs() < f32::EPSILON);
        assert_eq!(saved.llm.api_key.as_deref(), Some("secret"));

        // Reopening the window must show the persisted value.
        let reopened = SettingsDraft::load(&config_path).unwrap();
        assert_eq!(reopened.tts_speed, "1.25");
    }

    #[test]
    fn save_with_daemon_reports_applied_and_restart_required_fields() {
        let dir = tempfile::tempdir().unwrap();
        let config_path = dir.path().join("config.toml");
        let socket = dir.path().join("daemon.sock");
        let server = serve_once(&socket, |_request| Response::ConfigApplied {
            applied: vec!["tts.speed".into()],
            restart_required: vec!["audio.sample_rate".into()],
            notices: vec!["tts quality auto downgraded".into()],
        });

        let mut draft = SettingsDraft::from_config(&WroneConfig::default());
        draft.tts_speed = "1.25".into();
        let outcome = draft.save_with_daemon(&config_path, Some(&socket)).unwrap();

        let request = server.join().unwrap();
        let Request::SetConfig { config } = request else {
            panic!("expected SetConfig, got {request:?}");
        };
        assert!((config.tts.speed - 1.25).abs() < f32::EPSILON);

        let SaveOutcome::Applied {
            applied,
            restart_required,
            notices,
            ..
        } = &outcome
        else {
            panic!("expected applied, got {outcome:?}");
        };
        assert_eq!(applied, &vec!["tts.speed".to_string()]);
        assert_eq!(restart_required, &vec!["audio.sample_rate".to_string()]);
        assert_eq!(notices, &vec!["tts quality auto downgraded".to_string()]);
        let summary = outcome.summary();
        assert!(summary.contains("Applied now: tts.speed"), "{summary}");
        assert!(summary.contains("Restart Wrone"), "{summary}");
        assert!(summary.contains("auto downgraded"), "{summary}");
        // The daemon writes the file; the window must not write it again.
        assert!(!config_path.exists());
    }

    #[test]
    fn save_with_daemon_refuses_to_write_when_a_live_daemon_rejects() {
        let dir = tempfile::tempdir().unwrap();
        let config_path = dir.path().join("config.toml");
        let socket = dir.path().join("daemon.sock");
        let server = serve_once(&socket, |_request| Response::Error {
            code: "busy".into(),
            message: "cannot update configuration while the pipeline is Listening".into(),
        });

        let draft = SettingsDraft::from_config(&WroneConfig::default());
        let err = draft
            .save_with_daemon(&config_path, Some(&socket))
            .unwrap_err();

        assert!(matches!(err, WroneError::Busy(_)), "{err:?}");
        server.join().unwrap();
        assert!(!config_path.exists(), "rejected update must not write");
    }

    #[test]
    fn save_with_daemon_never_writes_when_the_socket_is_stale() {
        let dir = tempfile::tempdir().unwrap();
        let config_path = dir.path().join("config.toml");
        let socket = dir.path().join("daemon.sock");
        // A path that exists but is not a live socket: connecting fails
        // immediately. The window must report the error instead of writing
        // behind a daemon that may own this configuration.
        std::fs::write(&socket, b"stale").unwrap();
        let mut draft = SettingsDraft::from_config(&WroneConfig::default());
        draft.tts_speed = "1.25".into();

        let err = draft
            .save_with_daemon(&config_path, Some(&socket))
            .unwrap_err();

        assert!(matches!(err, WroneError::Ipc(_)), "{err:?}");
        assert!(
            !config_path.exists(),
            "stale socket must not fall back to a direct write"
        );
    }

    #[test]
    fn custom_config_without_a_socket_writes_that_file() {
        let dir = tempfile::tempdir().unwrap();
        let default_config = dir.path().join("default.toml");
        let custom_config = dir.path().join("custom.toml");
        let mut draft = SettingsDraft::from_config(&WroneConfig::default());
        draft.tts_speed = "0.8".into();

        // The resolver returns None for a custom config without --socket, so
        // this is the offline path for exactly that configuration file.
        let outcome = draft.save_with_daemon(&custom_config, None).unwrap();

        assert!(
            matches!(outcome, SaveOutcome::Offline { .. }),
            "{outcome:?}"
        );
        assert!(!default_config.exists());
        let saved = WroneConfig::load(&custom_config).unwrap();
        assert!((saved.tts.speed - 0.8).abs() < f32::EPSILON);
    }
}
