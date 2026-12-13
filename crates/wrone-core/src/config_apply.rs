//! Field classification for transactional runtime configuration (ADR-015).
//!
//! `SetConfig` carries a complete desired configuration. The daemon diffs it
//! against the current effective configuration and splits changed dotted keys
//! into hot-apply fields (effective immediately) and restart-required fields
//! (persisted, but only read at the next start).
//!
//! The hot list is an explicit allowlist. Any field that is not listed here is
//! restart-required by default, so a future config field cannot accidentally
//! become hot without a deliberate decision.

use std::collections::BTreeMap;

use wrone_foundation::Result;
use wrone_foundation::config::WroneConfig;

/// Fields that the running daemon can apply without a restart.
pub const HOT_APPLY_FIELDS: [&str; 8] = [
    "asr.endpoint_silence_ms",
    "ime.continuous_apps",
    "ime.continuous_hotkey",
    "privacy.log_transcripts",
    "privacy.retain_history",
    "tts.quality",
    "tts.speed",
    "tts.voice",
];

/// One applied configuration transaction split by effect.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConfigChanges {
    /// Changed hot fields, sorted by dotted path.
    pub applied: Vec<String>,
    /// Changed fields that need a restart, sorted by dotted path.
    pub restart_required: Vec<String>,
}

impl ConfigChanges {
    pub fn is_empty(&self) -> bool {
        self.applied.is_empty() && self.restart_required.is_empty()
    }

    pub fn applied_contains(&self, key: &str) -> bool {
        self.applied.iter().any(|field| field == key)
    }

    pub fn restart_contains(&self, key: &str) -> bool {
        self.restart_required.iter().any(|field| field == key)
    }
}

/// Compute the changed fields between two valid configurations.
///
/// Using the flattened config entries means every serialized leaf participates
/// in the diff, including optional paths and API keys. Values are compared in
/// memory only and never logged.
pub fn classify_changes(current: &WroneConfig, desired: &WroneConfig) -> Result<ConfigChanges> {
    let current: BTreeMap<String, serde_json::Value> = current.entries()?.into_iter().collect();
    let desired: BTreeMap<String, serde_json::Value> = desired.entries()?.into_iter().collect();

    let mut changes = ConfigChanges::default();
    for (key, desired_value) in &desired {
        if current.get(key) == Some(desired_value) {
            continue;
        }
        if HOT_APPLY_FIELDS.contains(&key.as_str()) {
            changes.applied.push(key.clone());
        } else {
            changes.restart_required.push(key.clone());
        }
    }
    // Removed keys cannot occur with the typed config, but a deserialized
    // document from another version could differ in shape. Treat a missing
    // desired key as restart-required rather than silently dropping it.
    for key in current.keys() {
        if !desired.contains_key(key) && !changes.restart_required.contains(key) {
            changes.restart_required.push(key.clone());
        }
    }
    changes.applied.sort();
    changes.restart_required.sort();
    Ok(changes)
}

/// Copy only hot-apply values from `desired` into `effective`.
///
/// Restart-required fields keep their old value so `GetConfig` reports what the
/// daemon is actually using, not what the file will use after a restart.
pub fn merge_hot_fields(effective: &mut WroneConfig, desired: &WroneConfig) {
    effective.asr.endpoint_silence_ms = desired.asr.endpoint_silence_ms;
    effective.tts.quality = desired.tts.quality;
    effective.tts.voice = desired.tts.voice.clone();
    effective.tts.speed = desired.tts.speed;
    effective.privacy.log_transcripts = desired.privacy.log_transcripts;
    effective.privacy.retain_history = desired.privacy.retain_history;
    effective.ime.continuous_hotkey = desired.ime.continuous_hotkey.clone();
    effective.ime.continuous_apps = desired.ime.continuous_apps.clone();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn changed<F: FnOnce(&mut WroneConfig)>(mutate: F) -> ConfigChanges {
        let current = WroneConfig::default();
        let mut desired = current.clone();
        mutate(&mut desired);
        classify_changes(&current, &desired).unwrap()
    }

    type FieldMutation = (&'static str, fn(&mut WroneConfig));

    #[test]
    fn every_hot_field_is_classified_as_applied() {
        let cases: [FieldMutation; 8] = [
            ("asr.endpoint_silence_ms", |config| {
                config.asr.endpoint_silence_ms = 900
            }),
            ("ime.continuous_apps", |config| {
                config.ime.continuous_apps = vec!["firefox".into()]
            }),
            ("ime.continuous_hotkey", |config| {
                config.ime.continuous_hotkey = "Super+Alt+Q".into()
            }),
            ("tts.quality", |config| {
                config.tts.quality = wrone_foundation::contracts::TtsQuality::High
            }),
            ("tts.voice", |config| config.tts.voice = Some("en".into())),
            ("tts.speed", |config| config.tts.speed = 1.25),
            ("privacy.log_transcripts", |config| {
                config.privacy.log_transcripts = true
            }),
            ("privacy.retain_history", |config| {
                config.privacy.retain_history = false
            }),
        ];
        for (key, mutate) in cases {
            let changes = changed(mutate);
            assert_eq!(changes.applied, vec![key.to_string()], "{key}");
            assert!(changes.restart_required.is_empty(), "{key}");
        }
    }

    #[test]
    fn restart_required_fields_are_never_applied() {
        let mut desired = WroneConfig::default();
        desired.audio.sample_rate = 48_000;
        desired.audio.device = Some("usb".into());
        desired.asr.model_dir = Some(PathBuf::from("/models/asr"));
        desired.asr.quality = wrone_foundation::contracts::AsrQuality::High;
        desired.llm.timeout_ms = 900;
        desired.llm.api_key = Some("secret".into());
        desired.tts.enabled = false;
        desired.tts.model_dir = Some(PathBuf::from("/models/tts"));
        desired.privacy.history_limit = 25;

        let changes = classify_changes(&WroneConfig::default(), &desired).unwrap();
        assert!(changes.applied.is_empty(), "{changes:?}");
        for key in [
            "audio.sample_rate",
            "audio.device",
            "asr.model_dir",
            "asr.quality",
            "llm.timeout_ms",
            "llm.api_key",
            "tts.enabled",
            "tts.model_dir",
            "privacy.history_limit",
        ] {
            assert!(changes.restart_contains(key), "missing {key}: {changes:?}");
        }
    }

    #[test]
    fn identity_change_is_empty() {
        let config = WroneConfig::default();
        assert!(classify_changes(&config, &config).unwrap().is_empty());
    }

    #[test]
    fn merge_only_copies_hot_fields() {
        let mut effective = WroneConfig::default();
        let mut desired = effective.clone();
        desired.asr.endpoint_silence_ms = 900;
        desired.tts.speed = 1.25;
        desired.audio.sample_rate = 48_000;
        desired.llm.timeout_ms = 900;
        desired.ime.continuous_hotkey = "Super+Alt+Q".into();
        desired.ime.continuous_apps = vec!["firefox".into()];

        merge_hot_fields(&mut effective, &desired);
        assert_eq!(effective.asr.endpoint_silence_ms, 900);
        assert!((effective.tts.speed - 1.25).abs() < f32::EPSILON);
        assert_eq!(effective.ime.continuous_hotkey, "Super+Alt+Q");
        assert_eq!(effective.ime.continuous_apps, vec!["firefox".to_string()]);
        assert_eq!(effective.audio.sample_rate, 16_000);
        assert_eq!(effective.llm.timeout_ms, 1500);
    }
}
