//! PipeWire input device discovery.
//!
//! `pw-record --target` silently falls back to the default device when the
//! target does not exist, which would record from the wrong microphone without
//! telling anyone (F-02: explicit failure beats silent substitution). Before
//! spawning capture we therefore ask `pw-dump` which sources exist and reject
//! an unknown target with the list of valid names.

use std::process::Command;

use serde_json::Value;
use wrone_foundation::{Result, WroneError};

/// The introspection command used to enumerate PipeWire nodes.
pub const PW_DUMP_COMMAND: &str = "pw-dump";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioDevice {
    /// Stable PipeWire node name (`alsa_input.*`, `bluez_input.*`, ...).
    pub name: String,
    pub description: Option<String>,
    pub nick: Option<String>,
    pub serial: Option<u64>,
    pub is_monitor: bool,
}

impl AudioDevice {
    /// Match the ways a user can name a device in `pw-record --target`:
    /// node name, nick, human description, or object serial.
    pub fn matches(&self, query: &str) -> bool {
        if let Some(serial) = self.serial
            && serial.to_string() == query
        {
            return true;
        }
        let query = query.trim();
        [
            Some(self.name.as_str()),
            self.nick.as_deref(),
            self.description.as_deref(),
        ]
        .into_iter()
        .flatten()
        .any(|candidate| candidate.eq_ignore_ascii_case(query))
    }
}

/// Parse the JSON printed by `pw-dump`.
pub fn parse_audio_sources(json: &str) -> Result<Vec<AudioDevice>> {
    let root: Value = serde_json::from_str(json)
        .map_err(|err| WroneError::Audio(format!("cannot parse pw-dump output: {err}")))?;
    let objects = root
        .as_array()
        .ok_or_else(|| WroneError::Audio("pw-dump output is not an array".into()))?;

    let mut devices = Vec::new();
    for object in objects {
        let props = &object["info"]["props"];
        let class = props["media.class"].as_str().unwrap_or_default();
        if !class.starts_with("Audio/Source") {
            continue;
        }
        let Some(name) = props["node.name"].as_str() else {
            continue;
        };
        devices.push(AudioDevice {
            name: name.to_string(),
            description: props["node.description"].as_str().map(str::to_string),
            nick: props["node.nick"].as_str().map(str::to_string),
            serial: props["object.serial"].as_u64(),
            is_monitor: props["stream.monitor"].as_bool().unwrap_or(false),
        });
    }
    devices.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(devices)
}

/// Query the running PipeWire daemon.
pub fn list_audio_sources() -> Result<Vec<AudioDevice>> {
    let output = Command::new(PW_DUMP_COMMAND)
        .arg("--no-colors")
        .output()
        .map_err(|err| {
            WroneError::Audio(format!(
                "cannot run {PW_DUMP_COMMAND} to verify the capture device: {err}"
            ))
        })?;
    if !output.status.success() {
        return Err(WroneError::Audio(format!(
            "{PW_DUMP_COMMAND} exited with {}",
            output.status
        )));
    }
    parse_audio_sources(&String::from_utf8_lossy(&output.stdout))
}

/// Verify a requested device before starting capture.
///
/// A missing `pw-dump` binary degrades to a warning: the host may still be
/// able to capture, and refusing to record would be worse than trying. When
/// `pw-dump` answers, an unknown device is a hard error.
pub fn validate_device(device: &str) -> Result<()> {
    match list_audio_sources() {
        Ok(devices) => validate_against(&devices, device),
        Err(err) => {
            tracing::warn!(%err, "cannot verify capture device; continuing");
            Ok(())
        }
    }
}

pub fn validate_against(devices: &[AudioDevice], device: &str) -> Result<()> {
    if devices.iter().any(|candidate| candidate.matches(device)) {
        return Ok(());
    }
    let available = devices
        .iter()
        .take(10)
        .map(|candidate| candidate.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    Err(WroneError::Audio(format!(
        "audio device `{device}` not found; available sources: {}",
        if available.is_empty() {
            "<none>"
        } else {
            &available
        }
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DUMP: &str = r#"[
      {"type": "PipeWire:Interface:Node",
       "info": {"props": {"media.class": "Audio/Source",
                          "node.name": "alsa_input.pci",
                          "node.description": "Built-in Audio Analog Stereo",
                          "object.serial": 62}}},
      {"type": "PipeWire:Interface:Node",
       "info": {"props": {"media.class": "Audio/Source",
                          "node.name": "bluez_input.headset",
                          "node.nick": "WH-1000XM4",
                          "object.serial": 51}}},
      {"type": "PipeWire:Interface:Node",
       "info": {"props": {"media.class": "Audio/Sink",
                          "node.name": "alsa_output.pci"}}}
    ]"#;

    #[test]
    fn parses_sources_and_ignores_sinks() {
        let devices = parse_audio_sources(DUMP).unwrap();
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[1].name, "bluez_input.headset");
        assert_eq!(devices[1].nick.as_deref(), Some("WH-1000XM4"));
        assert_eq!(devices[0].serial, Some(62));
    }

    #[test]
    fn matches_name_nick_description_and_serial() {
        let devices = parse_audio_sources(DUMP).unwrap();
        assert!(validate_against(&devices, "alsa_input.pci").is_ok());
        assert!(validate_against(&devices, "WH-1000XM4").is_ok());
        assert!(validate_against(&devices, "built-in audio analog stereo").is_ok());
        assert!(validate_against(&devices, "62").is_ok());
    }

    #[test]
    fn unknown_device_lists_available_sources() {
        let devices = parse_audio_sources(DUMP).unwrap();
        let err = validate_against(&devices, "definitely-not-a-device").unwrap_err();
        let message = err.to_string();
        assert!(message.contains("definitely-not-a-device"));
        assert!(message.contains("alsa_input.pci"));
    }
}
