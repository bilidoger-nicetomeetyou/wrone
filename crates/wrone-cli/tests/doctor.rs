#![cfg(unix)]

//! End-to-end tests for `wrone doctor --json` (issue #4).
//!
//! Every test runs the real binary against an isolated XDG sandbox. The
//! config directory lives under the fake `$HOME` so home-directory redaction
//! is observable in the output.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};

use serde_json::Value;
use tempfile::TempDir;

struct Sandbox {
    root: TempDir,
}

impl Sandbox {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        for dir in ["home/.config", "data", "cache", "run"] {
            fs::create_dir_all(root.path().join(dir)).unwrap();
        }
        Self { root }
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_wrone"));
        command
            .env("HOME", self.home())
            .env("XDG_CONFIG_HOME", self.home().join(".config"))
            .env("XDG_DATA_HOME", self.root.path().join("data"))
            .env("XDG_CACHE_HOME", self.root.path().join("cache"))
            .env("XDG_RUNTIME_DIR", self.root.path().join("run"))
            .env("WRONE_NO_NOTIFY", "1")
            .env_remove("WRONE_MODELS_DIR")
            .env_remove("WRONE_MODELS_MANIFEST");
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command().args(args).output().unwrap()
    }

    fn home(&self) -> PathBuf {
        self.root.path().join("home")
    }

    fn config_path(&self) -> PathBuf {
        self.home().join(".config/wrone/config.toml")
    }
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn doctor_json(sandbox: &Sandbox) -> (Value, Output) {
    let output = sandbox.run(&["doctor", "--json"]);
    let text = stdout(&output);
    let value: Value = serde_json::from_str(&text)
        .unwrap_or_else(|err| panic!("doctor --json is not valid JSON ({err}):\n{text}"));
    (value, output)
}

#[test]
fn doctor_json_emits_the_stable_schema_and_redacts_home() {
    let sandbox = Sandbox::new();
    let (value, output) = doctor_json(&sandbox);

    assert_eq!(value["schema"], "wrone.doctor.v1");
    let checks = value["checks"].as_array().unwrap();
    assert!(!checks.is_empty());
    for check in checks {
        let status = check["status"].as_str().unwrap();
        assert!(
            matches!(status, "ok" | "warn" | "fail" | "not_run"),
            "unexpected status {status}"
        );
        assert!(check["id"].is_string());
        assert!(check["detail"].is_string());
    }
    let summary = &value["summary"];
    assert_eq!(summary["total"].as_u64().unwrap(), checks.len() as u64);

    let text = stdout(&output);
    let home = sandbox.home().display().to_string();
    assert!(!text.contains(&home), "home directory leaked:\n{text}");
    assert!(text.contains("$HOME"), "paths were not redacted:\n{text}");
    assert!(
        output.status.success(),
        "a clean sandbox must not fail checks:\n{text}"
    );
}

#[test]
fn doctor_json_exits_one_when_a_check_fails() {
    let sandbox = Sandbox::new();
    let path = sandbox.config_path();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "[llm]\ntimeout_ms = 900\n").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();

    let (value, output) = doctor_json(&sandbox);
    assert_eq!(output.status.code(), Some(1));
    assert!(value["summary"]["fail"].as_u64().unwrap() >= 1);
    let failing: Vec<&str> = value["checks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|check| check["status"] == "fail")
        .filter_map(|check| check["id"].as_str())
        .collect();
    assert!(
        failing.contains(&"config_permissions"),
        "unexpected failures: {failing:?}"
    );
}

#[test]
fn doctor_json_reports_a_missing_model_as_a_warning() {
    let sandbox = Sandbox::new();
    let manifest = sandbox.root.path().join("models.toml");
    fs::write(
        &manifest,
        r#"
version = 1

[[profiles]]
id = "asr-test"
kind = "asr"
display_name = "Test ASR"
license = "Apache-2.0"
source_url = "https://example.invalid/test"
runtime = "sherpa-onnx"

[[profiles.files]]
path = "data.txt"
sha256 = "5891b5b522d5df086d0ff0b110fbd9d21bb4fc7163af34d08286a2e846f6be03"
size = 6
"#,
    )
    .unwrap();

    let output = sandbox
        .command()
        .args(["doctor", "--json"])
        .env("WRONE_MODELS_MANIFEST", &manifest)
        .output()
        .unwrap();
    let value: Value = serde_json::from_str(&stdout(&output)).unwrap();

    assert!(
        output.status.success(),
        "a missing model is a warning, not a failure:\n{}",
        stdout(&output)
    );
    let model = value["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|check| check["id"] == "model:asr-test")
        .expect("missing model:asr-test check");
    assert_eq!(model["status"], "warn");
    assert!(
        model["hint"]
            .as_str()
            .unwrap()
            .contains("wrone models download"),
        "missing download hint: {model}"
    );
}

#[test]
fn doctor_without_the_flag_keeps_human_output() {
    let sandbox = Sandbox::new();
    let output = sandbox.run(&["doctor"]);
    let text = stdout(&output);
    assert!(
        output.status.success(),
        "human doctor failed:\n{text}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(text.starts_with("wrone doctor\n"), "{text}");
    assert!(
        serde_json::from_str::<Value>(&text).is_err(),
        "human output must not be JSON:\n{text}"
    );
}
