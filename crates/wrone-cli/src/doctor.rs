//! Machine-readable `wrone doctor` report (issue #4).
//!
//! The human renderer in `main.rs` stays the default. This module builds the
//! `--json` report from the same probes (PATH lookup, model manifest,
//! configuration permissions, IBus) so both views describe one environment.
//! The schema is stable: `wrone.doctor.v1`.

use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::Serialize;
use wrone_foundation::config::WroneConfig;
use wrone_foundation::models::ModelManifest;
use wrone_foundation::paths::WronePaths;

pub const SCHEMA: &str = "wrone.doctor.v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    Ok,
    Warn,
    Fail,
    NotRun,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Check {
    pub id: String,
    pub status: CheckStatus,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

impl Check {
    pub fn new(id: impl Into<String>, status: CheckStatus, detail: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            status,
            detail: detail.into(),
            hint: None,
        }
    }

    pub fn ok(id: impl Into<String>, detail: impl Into<String>) -> Self {
        Self::new(id, CheckStatus::Ok, detail)
    }

    pub fn warn(id: impl Into<String>, detail: impl Into<String>) -> Self {
        Self::new(id, CheckStatus::Warn, detail)
    }

    pub fn fail(id: impl Into<String>, detail: impl Into<String>) -> Self {
        Self::new(id, CheckStatus::Fail, detail)
    }

    pub fn not_run(id: impl Into<String>, detail: impl Into<String>) -> Self {
        Self::new(id, CheckStatus::NotRun, detail)
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Summary {
    pub ok: usize,
    pub warn: usize,
    pub fail: usize,
    pub not_run: usize,
    pub total: usize,
}

impl Summary {
    fn from_checks(checks: &[Check]) -> Self {
        let mut summary = Self::default();
        for check in checks {
            match check.status {
                CheckStatus::Ok => summary.ok += 1,
                CheckStatus::Warn => summary.warn += 1,
                CheckStatus::Fail => summary.fail += 1,
                CheckStatus::NotRun => summary.not_run += 1,
            }
            summary.total += 1;
        }
        summary
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Report {
    pub schema: &'static str,
    pub checks: Vec<Check>,
    pub summary: Summary,
}

impl Report {
    /// Build a report and redact the home directory from every free-form
    /// string, so a check detail or hint can never leak an absolute path.
    pub fn new(checks: Vec<Check>) -> Self {
        let home = std::env::var_os("HOME")
            .filter(|home| !home.is_empty())
            .map(PathBuf::from);
        let checks: Vec<Check> = checks
            .into_iter()
            .map(|mut check| {
                if let Some(home) = &home {
                    check.detail = redact_text(&check.detail, home);
                    check.hint = check.hint.map(|hint| redact_text(&hint, home));
                }
                check
            })
            .collect();
        let summary = Summary::from_checks(&checks);
        Self {
            schema: SCHEMA,
            checks,
            summary,
        }
    }

    /// 0 when no check failed, 1 when at least one check failed.
    pub fn exit_code(&self) -> i32 {
        if self.summary.fail == 0 { 0 } else { 1 }
    }
}

/// Replace `home` with `$HOME` when it is a complete path prefix.
///
/// `/home/alice2` must not become `$HOME2`, so the match only counts at a
/// path boundary (end of string or `/`).
pub fn redact_text(text: &str, home: &Path) -> String {
    let home = home.display().to_string();
    let home = home.trim_end_matches('/');
    if home.is_empty() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(index) = rest.find(home) {
        let (before, after) = rest.split_at(index);
        out.push_str(before);
        let tail = &after[home.len()..];
        if tail.is_empty() || tail.starts_with('/') {
            out.push_str("$HOME");
        } else {
            out.push_str(home);
        }
        rest = tail;
    }
    out.push_str(rest);
    out
}

pub(crate) fn which(binary: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(binary))
        .find(|candidate| candidate.is_file())
}

/// Run `wrone doctor --json`: print the report and exit 1 on any failure.
pub fn run_json(explicit: Option<PathBuf>) -> Result<()> {
    let (paths, config) = crate::load_config(explicit.clone())?;
    let config_path = explicit.unwrap_or_else(|| paths.config_file());
    let checks = collect(&paths, &config, &config_path)?;
    let report = Report::new(checks);
    println!("{}", serde_json::to_string_pretty(&report)?);
    if report.exit_code() != 0 {
        std::process::exit(1);
    }
    Ok(())
}

fn collect(paths: &WronePaths, config: &WroneConfig, config_path: &Path) -> Result<Vec<Check>> {
    let mut checks = vec![
        Check::ok("version", format!("wrone {}", env!("CARGO_PKG_VERSION"))),
        os_check(),
        desktop_check(),
        ibus_check()?,
        pipewire_check(),
        curl_check(),
    ];
    if config.llm.enabled {
        checks.push(llama_server_check(&config.llm.server_binary));
    }
    checks.push(config_check(config_path));
    checks.push(config_permissions_check(config_path));
    checks.push(model_dir_check(
        "asr_model_dir",
        "ASR",
        config.asr.model_dir.as_deref(),
        &config.asr.profile,
    ));
    checks.push(model_dir_check(
        "tts_model_dir",
        "TTS",
        config.tts.model_dir.as_deref(),
        &config.tts.profile,
    ));
    if config.llm.enabled {
        checks.push(llm_model_check(config.llm.model.as_deref()));
    }
    checks.extend(models_checks(paths));
    Ok(checks)
}

fn os_check() -> Check {
    let arch = std::env::consts::ARCH;
    match os_release_pretty_name() {
        Some(name) => Check::ok("os", format!("{name} ({arch})")),
        None => Check::warn("os", format!("unknown distribution ({arch})"))
            .with_hint("Ubuntu 26.04 or a compatible distribution is expected"),
    }
}

fn os_release_pretty_name() -> Option<String> {
    let text = std::fs::read_to_string("/etc/os-release").ok()?;
    text.lines().find_map(|line| {
        line.strip_prefix("PRETTY_NAME=")
            .map(|value| value.trim().trim_matches('"').to_string())
            .filter(|value| !value.is_empty())
    })
}

fn desktop_check() -> Check {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP")
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "desktop unknown".to_string());
    let session = std::env::var("XDG_SESSION_TYPE")
        .ok()
        .filter(|value| !value.is_empty())
        .or_else(|| std::env::var_os("WAYLAND_DISPLAY").map(|_| "wayland".to_string()))
        .unwrap_or_else(|| "unknown".to_string());
    let detail = format!("{desktop}; session {session}");
    if session == "wayland" {
        Check::ok("desktop", detail)
    } else {
        Check::warn("desktop", detail)
            .with_hint("GNOME on Wayland is the supported target; other sessions are best effort")
    }
}

fn ibus_check() -> Result<Check> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let result = runtime.block_on(async {
        let control = wrone_core::ibus_control::ZbusIbusControl::connect().await?;
        control.get_global_engine().await
    });
    Ok(match result {
        Ok(engine) => Check::ok("ibus", format!("global engine {engine}")),
        Err(err) => Check::warn("ibus", err.to_string())
            .with_hint("start ibus-daemon and select the Wrone engine; see README"),
    })
}

fn pipewire_check() -> Check {
    let record = which("pw-record");
    let play = which("pw-play");
    match (record, play) {
        (Some(record), Some(play)) => Check::ok(
            "pipewire",
            format!("pw-record {}, pw-play {}", record.display(), play.display()),
        ),
        (record, play) => {
            let mut missing = Vec::new();
            if record.is_none() {
                missing.push("pw-record");
            }
            if play.is_none() {
                missing.push("pw-play");
            }
            Check::warn(
                "pipewire",
                format!("missing {} in PATH", missing.join(", ")),
            )
            .with_hint("install PipeWire tools (pipewire-bin) for audio capture and playback")
        }
    }
}

fn curl_check() -> Check {
    match which("curl") {
        Some(path) => Check::ok("curl", path.display().to_string()),
        None => Check::warn("curl", "not found in PATH").with_hint(
            "model downloads are disabled without curl; use an offline bundle or import",
        ),
    }
}

fn llama_server_check(binary: &Path) -> Check {
    match which(&binary.to_string_lossy()) {
        Some(path) => Check::ok("llama_server", path.display().to_string()),
        None => Check::warn("llama_server", format!("not found ({})", binary.display()))
            .with_hint("install llama.cpp or set llm.server_binary"),
    }
}

fn config_check(config_path: &Path) -> Check {
    if config_path.is_file() {
        Check::ok("config", format!("loaded from {}", config_path.display()))
    } else {
        Check::not_run(
            "config",
            format!(
                "{} is not created; defaults are in use",
                config_path.display()
            ),
        )
        .with_hint("`wrone config set <key> <value>` writes the configuration")
    }
}

#[cfg(unix)]
fn config_permissions_check(config_path: &Path) -> Check {
    use std::os::unix::fs::PermissionsExt;

    let metadata = match std::fs::metadata(config_path) {
        Ok(metadata) => metadata,
        Err(_) => {
            return Check::not_run(
                "config_permissions",
                format!("{} does not exist yet", config_path.display()),
            );
        }
    };
    let mode = metadata.permissions().mode() & 0o777;
    if mode & 0o077 == 0 {
        Check::ok(
            "config_permissions",
            format!("{} mode {mode:03o}", config_path.display()),
        )
    } else {
        Check::fail(
            "config_permissions",
            format!(
                "{} mode {mode:03o} is readable by other users",
                config_path.display()
            ),
        )
        .with_hint(format!(
            "chmod 600 {}; the file may contain the llama-server API key",
            config_path.display()
        ))
    }
}

#[cfg(not(unix))]
fn config_permissions_check(config_path: &Path) -> Check {
    Check::not_run(
        "config_permissions",
        format!(
            "permission checks are not implemented for this platform: {}",
            config_path.display()
        ),
    )
}

fn model_dir_check(id: &str, kind: &str, configured: Option<&Path>, profile: &str) -> Check {
    match configured {
        Some(dir) if dir.is_dir() => Check::ok(id, format!("{kind} model dir {}", dir.display())),
        Some(dir) => Check::warn(
            id,
            format!("{kind} model dir {} is not a directory", dir.display()),
        )
        .with_hint(format!(
            "wrone models list; wrone models download {profile} (or bundle/import)"
        )),
        None => Check::warn(id, format!("{kind} model dir is not configured/imported")).with_hint(
            format!("wrone models list; wrone models download {profile} (or bundle/import)"),
        ),
    }
}

fn llm_model_check(configured: Option<&Path>) -> Check {
    match configured {
        Some(path) if path.is_file() => Check::ok("llm_model", path.display().to_string()),
        Some(path) => Check::warn("llm_model", format!("{} is not a file", path.display()))
            .with_hint("wrone models list; wrone models download <profile> (or bundle/import)"),
        None => Check::warn("llm_model", "LLM model file is not configured/imported")
            .with_hint("wrone models list; wrone models download <profile> (or bundle/import)"),
    }
}

fn models_checks(paths: &WronePaths) -> Vec<Check> {
    let mut checks = Vec::new();
    let manifest_path = match crate::models_cmd::manifest_path(None) {
        Ok(path) => path,
        Err(_) => {
            checks.push(
                Check::warn("models_manifest", "model manifest not found")
                    .with_hint("set WRONE_MODELS_MANIFEST or install framework/models.toml"),
            );
            return checks;
        }
    };
    let manifest = match ModelManifest::load(&manifest_path) {
        Ok(manifest) => {
            checks.push(Check::ok(
                "models_manifest",
                format!(
                    "{} profiles from {}",
                    manifest.profiles.len(),
                    manifest_path.display()
                ),
            ));
            manifest
        }
        Err(err) => {
            checks.push(
                Check::fail("models_manifest", err.to_string()).with_hint(format!(
                    "wrone models list --manifest {}",
                    manifest_path.display()
                )),
            );
            return checks;
        }
    };
    let root = crate::models_cmd::models_root().unwrap_or_else(|_| paths.models_dir());
    for profile in &manifest.profiles {
        let path = root.join(&profile.id);
        let id = format!("model:{}", profile.id);
        // Size-only inspection: doctor must stay fast even with multi-GB
        // models. `wrone models verify <profile>` does the deep hash check.
        let check = match crate::models_cmd::inspect_profile(profile, &path, false) {
            Ok(inspection) if inspection.is_ok() => {
                Check::ok(id, format!("{} {}", path.display(), inspection.summary()))
            }
            Ok(inspection) if !inspection.dir_exists => {
                Check::warn(id, format!("{} not installed", path.display())).with_hint(format!(
                    "wrone models download {} (or import/bundle)",
                    profile.id
                ))
            }
            Ok(inspection) => Check::fail(
                id,
                format!("{} {}", path.display(), inspection.issues.join("; ")),
            )
            .with_hint(format!("wrone models verify {}", profile.id)),
            Err(err) => Check::fail(id, err.to_string())
                .with_hint(format!("wrone models verify {}", profile.id)),
        };
        checks.push(check);
    }
    checks
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(id: &str, status: CheckStatus) -> Check {
        Check::new(id, status, "detail")
    }

    #[test]
    fn report_has_the_stable_schema_and_counted_summary() {
        let report = Report::new(vec![
            check("a", CheckStatus::Ok),
            check("b", CheckStatus::Warn),
            check("c", CheckStatus::Fail),
            check("d", CheckStatus::NotRun),
            check("e", CheckStatus::Ok),
        ]);
        let value = serde_json::to_value(&report).unwrap();
        assert_eq!(value["schema"], "wrone.doctor.v1");
        assert_eq!(value["summary"]["ok"], 2);
        assert_eq!(value["summary"]["warn"], 1);
        assert_eq!(value["summary"]["fail"], 1);
        assert_eq!(value["summary"]["not_run"], 1);
        assert_eq!(value["summary"]["total"], 5);
        let checks = value["checks"].as_array().unwrap();
        assert_eq!(checks.len(), 5);
        assert_eq!(checks[0]["id"], "a");
        assert_eq!(checks[0]["status"], "ok");
        assert_eq!(checks[0]["detail"], "detail");
        assert!(checks[0].get("hint").is_none());
    }

    #[test]
    fn exit_code_is_one_only_when_a_check_fails() {
        for status in [CheckStatus::Ok, CheckStatus::Warn, CheckStatus::NotRun] {
            assert_eq!(Report::new(vec![check("a", status)]).exit_code(), 0);
        }
        assert_eq!(
            Report::new(vec![
                check("a", CheckStatus::Warn),
                check("b", CheckStatus::Fail),
            ])
            .exit_code(),
            1
        );
    }

    #[test]
    fn redacts_home_only_at_path_boundaries() {
        let home = Path::new("/home/alice");
        assert_eq!(
            redact_text("/home/alice/.config/wrone/config.toml", home),
            "$HOME/.config/wrone/config.toml"
        );
        assert_eq!(redact_text("/home/alice", home), "$HOME");
        assert_eq!(
            redact_text("/home/alice/models", Path::new("/home/alice/")),
            "$HOME/models"
        );
        assert_eq!(
            redact_text("/home/alice2/models", home),
            "/home/alice2/models"
        );
        assert_eq!(redact_text("no paths here", home), "no paths here");
        assert_eq!(redact_text("/home/alice", Path::new("/")), "/home/alice");
        assert_eq!(redact_text("/home/alice", Path::new("")), "/home/alice");
    }

    #[test]
    fn status_serializes_as_snake_case() {
        assert_eq!(serde_json::to_value(CheckStatus::Ok).unwrap(), "ok");
        assert_eq!(serde_json::to_value(CheckStatus::Warn).unwrap(), "warn");
        assert_eq!(serde_json::to_value(CheckStatus::Fail).unwrap(), "fail");
        assert_eq!(
            serde_json::to_value(CheckStatus::NotRun).unwrap(),
            "not_run"
        );
    }

    #[test]
    fn hints_are_optional_and_kept_when_set() {
        let check = Check::warn("x", "detail").with_hint("do something");
        let value = serde_json::to_value(&check).unwrap();
        assert_eq!(value["hint"], "do something");
    }
}
