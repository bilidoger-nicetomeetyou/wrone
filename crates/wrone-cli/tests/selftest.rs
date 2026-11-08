#![cfg(unix)]

//! Regression tests for `wrone selftest` (W-035).
//!
//! The selftest injects deterministic mock ASR/LLM/TTS implementations, so it
//! must not be disabled by a user config that turns the real engines off. It
//! also must never rewrite the user's configuration file.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use tempfile::TempDir;

struct Sandbox {
    root: TempDir,
}

impl Sandbox {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        for dir in ["cfg", "data", "cache", "run", "home"] {
            fs::create_dir_all(root.path().join(dir)).unwrap();
        }
        Self { root }
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_wrone"));
        command
            .env("HOME", self.root.path().join("home"))
            .env("XDG_CONFIG_HOME", self.root.path().join("cfg"))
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

    fn write_config(&self, relative_path: &str, contents: &str) -> PathBuf {
        let path = self.root.path().join(relative_path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&path, contents).unwrap();
        path
    }
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn path_arg(path: &Path) -> &str {
    path.to_str().unwrap()
}

#[test]
fn selftest_ignores_disabled_llm_and_tts_in_user_config() {
    let sandbox = Sandbox::new();
    let config = sandbox.write_config(
        "config.toml",
        "[llm]\nenabled = false\n\n[tts]\nenabled = false\n",
    );
    let before = fs::read(&config).unwrap();

    let output = sandbox.run(&["selftest", "--config", path_arg(&config)]);

    assert!(
        output.status.success(),
        "selftest failed; stdout:\n{}\nstderr:\n{}",
        stdout(&output),
        stderr(&output)
    );
    assert!(
        stdout(&output).contains("selftest PASS"),
        "missing PASS line; stdout:\n{}",
        stdout(&output)
    );
    assert_eq!(
        fs::read(&config).unwrap(),
        before,
        "selftest must not rewrite the user configuration"
    );
}

#[test]
fn selftest_still_rejects_invalid_user_config() {
    let sandbox = Sandbox::new();
    let config = sandbox.write_config("config.toml", "[llm]\nenabled = \"not-a-boolean\"\n");

    let output = sandbox.run(&["selftest", "--config", path_arg(&config)]);

    assert!(
        !output.status.success(),
        "invalid config must fail; stdout:\n{}",
        stdout(&output)
    );
    assert!(
        stderr(&output).contains("cannot load config"),
        "expected a load error; stderr:\n{}",
        stderr(&output)
    );
}
