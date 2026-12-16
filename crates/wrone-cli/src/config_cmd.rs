//! `wrone config` subcommand (W-016).
//!
//! The dotted-path logic lives in `wrone-foundation`; this module only maps
//! CLI arguments to it and formats values for the terminal. Secrets are
//! redacted here so evidence logs never contain the llama-server key.

use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::Subcommand;
use serde_json::Value;
use wrone_foundation::config::WroneConfig;
use wrone_foundation::i18n::{gettext, gettext_args};
use wrone_foundation::paths::WronePaths;

#[derive(Debug, Subcommand)]
pub enum ConfigAction {
    /// Print one value by dotted path.
    Get {
        /// Dotted key, for example `llm.timeout_ms`.
        key: String,
        #[arg(long)]
        config: Option<PathBuf>,
    },
    /// Set one value; the type is inferred from the current config.
    Set {
        /// Dotted key, for example `llm.timeout_ms`.
        key: String,
        /// New value. Arrays use JSON syntax, for example '["--no-webui"]'.
        value: String,
        #[arg(long)]
        config: Option<PathBuf>,
    },
    /// Clear an optional value (sets it to null).
    Unset {
        /// Dotted key, for example `audio.device`.
        key: String,
        #[arg(long)]
        config: Option<PathBuf>,
    },
    /// Print every effective value as a dotted key.
    List {
        #[arg(long)]
        config: Option<PathBuf>,
    },
}

pub fn run(action: ConfigAction) -> Result<()> {
    match action {
        ConfigAction::Get { key, config } => get(&key, config),
        ConfigAction::Set { key, value, config } => set(&key, &value, config),
        ConfigAction::Unset { key, config } => unset(&key, config),
        ConfigAction::List { config } => list(config),
    }
}

fn target(explicit: Option<PathBuf>) -> Result<PathBuf> {
    let paths = WronePaths::discover()?;
    Ok(explicit.unwrap_or_else(|| paths.config_file()))
}

fn get(key: &str, explicit: Option<PathBuf>) -> Result<()> {
    let path = target(explicit)?;
    let config = WroneConfig::load_or_default(&path).with_context(|| {
        gettext_args(
            "cannot load config {path}",
            &[("path", &path.display().to_string())],
        )
    })?;
    let value = config.get_value(key)?;
    println!("{}", format_value_for_key(key, &value));
    Ok(())
}

fn set(key: &str, value: &str, explicit: Option<PathBuf>) -> Result<()> {
    let path = target(explicit)?;
    let mut config = WroneConfig::load_or_default(&path).with_context(|| {
        gettext_args(
            "cannot load config {path}",
            &[("path", &path.display().to_string())],
        )
    })?;
    config.set_value(key, value)?;
    config.save(&path).with_context(|| {
        gettext_args(
            "cannot write {path}",
            &[("path", &path.display().to_string())],
        )
    })?;
    let value = config.get_value(key)?;
    println!("{key} = {}", format_value_for_key(key, &value));
    println!(
        "{}",
        gettext_args("wrote {path}", &[("path", &path.display().to_string())])
    );
    Ok(())
}

fn unset(key: &str, explicit: Option<PathBuf>) -> Result<()> {
    let path = target(explicit)?;
    let mut config = WroneConfig::load_or_default(&path).with_context(|| {
        gettext_args(
            "cannot load config {path}",
            &[("path", &path.display().to_string())],
        )
    })?;
    config.unset_value(key)?;
    config.save(&path).with_context(|| {
        gettext_args(
            "cannot write {path}",
            &[("path", &path.display().to_string())],
        )
    })?;
    println!("{key} = null");
    println!(
        "{}",
        gettext_args("wrote {path}", &[("path", &path.display().to_string())])
    );
    Ok(())
}

fn list(explicit: Option<PathBuf>) -> Result<()> {
    let path = target(explicit)?;
    let config = WroneConfig::load_or_default(&path).with_context(|| {
        gettext_args(
            "cannot load config {path}",
            &[("path", &path.display().to_string())],
        )
    })?;
    let entries = config.entries()?;
    let width = entries
        .iter()
        .map(|(key, _)| key.len())
        .max()
        .unwrap_or_default();
    for (key, value) in entries {
        println!("{key:width$} = {}", format_value_for_key(&key, &value));
    }
    Ok(())
}

fn format_value_for_key(key: &str, value: &Value) -> String {
    // The llama-server key is stored in a 0600 file; keep it out of terminal
    // output and evidence logs.
    if key == "llm.api_key" && matches!(value, Value::String(text) if !text.is_empty()) {
        return gettext("<redacted>");
    }
    match value {
        Value::String(text) => text.clone(),
        Value::Null => "null".to_string(),
        Value::Array(_) | Value::Object(_) => {
            serde_json::to_string(value).unwrap_or_else(|_| gettext("<invalid>"))
        }
        other => other.to_string(),
    }
}
