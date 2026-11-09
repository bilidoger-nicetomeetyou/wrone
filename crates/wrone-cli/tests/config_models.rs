#![cfg(unix)]

//! End-to-end tests for `wrone config` and `wrone models`.
//!
//! Every test runs the real binary against an isolated XDG sandbox, so the
//! developer's own configuration and model directory are never touched.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use tempfile::TempDir;

const HELLO_SHA256: &str = "5891b5b522d5df086d0ff0b110fbd9d21bb4fc7163af34d08286a2e846f6be03";
const CORRUPTED_SHA256: &str = "8b128914480c08c1d7a9c8a8ef78487f4f21cbc802a8134aa3850c9501571a15";

struct Sandbox {
    root: TempDir,
}

impl Sandbox {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        for dir in ["cfg", "data", "cache", "run"] {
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
            .env_remove("WRONE_MODELS_DIR")
            .env_remove("WRONE_MODELS_MANIFEST");
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command().args(args).output().unwrap()
    }

    fn config_path(&self) -> PathBuf {
        self.root.path().join("cfg/wrone/config.toml")
    }

    fn models_dir(&self) -> PathBuf {
        self.root.path().join("data/wrone/models")
    }
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn assert_success(output: &Output) {
    assert!(
        output.status.success(),
        "command failed\nstdout:\n{}\nstderr:\n{}",
        stdout(output),
        stderr(output)
    );
}

fn assert_failure(output: &Output, needle: &str) {
    assert!(
        !output.status.success(),
        "command unexpectedly succeeded\nstdout:\n{}",
        stdout(output)
    );
    let combined = format!("{}{}", stdout(output), stderr(output));
    assert!(
        combined.contains(needle),
        "output does not contain {needle:?}:\n{combined}"
    );
}

fn write_manifest(dir: &Path, sha256: &str) -> PathBuf {
    let path = dir.join("models.toml");
    fs::write(
        &path,
        format!(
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
sha256 = "{sha256}"
size = 6
"#
        ),
    )
    .unwrap();
    path
}

fn write_source(dir: &Path) -> PathBuf {
    let source = dir.join("source");
    fs::create_dir_all(&source).unwrap();
    fs::write(source.join("data.txt"), "hello\n").unwrap();
    source
}

#[test]
fn config_set_persists_and_reads_back_with_private_permissions() {
    let sandbox = Sandbox::new();
    let output = sandbox.run(&["config", "set", "llm.timeout_ms", "900"]);
    assert_success(&output);

    let path = sandbox.config_path();
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains("timeout_ms = 900"), "{text}");
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );

    assert_eq!(
        stdout(&sandbox.run(&["config", "get", "llm.timeout_ms"])),
        "900\n"
    );

    assert_success(&sandbox.run(&["config", "set", "tts.speed", "1.25"]));
    assert_eq!(
        stdout(&sandbox.run(&["config", "get", "tts.speed"])),
        "1.25\n"
    );

    assert_success(&sandbox.run(&["config", "set", "llm.enabled", "false"]));
    assert_eq!(
        stdout(&sandbox.run(&["config", "get", "llm.enabled"])),
        "false\n"
    );

    assert_success(&sandbox.run(&["config", "set", "audio.device", "usb mic"]));
    assert_eq!(
        stdout(&sandbox.run(&["config", "get", "audio.device"])),
        "usb mic\n"
    );

    assert_success(&sandbox.run(&[
        "config",
        "set",
        "llm.extra_args",
        r#"["--no-webui","--threads","4"]"#,
    ]));
    assert_eq!(
        stdout(&sandbox.run(&["config", "get", "llm.extra_args"])),
        "[\"--no-webui\",\"--threads\",\"4\"]\n"
    );
}

#[test]
fn config_output_redacts_the_llama_api_key() {
    let sandbox = Sandbox::new();
    assert_success(&sandbox.run(&["config", "set", "llm.api_key", "super-secret"]));

    assert_eq!(
        stdout(&sandbox.run(&["config", "get", "llm.api_key"])),
        "<redacted>\n"
    );
    let list = stdout(&sandbox.run(&["config", "list"]));
    assert!(list.contains("llm.api_key"), "{list}");
    assert!(list.contains("<redacted>"), "{list}");
    assert!(!list.contains("super-secret"), "{list}");

    // The key is still persisted for llama-server, in the private file.
    let text = fs::read_to_string(sandbox.config_path()).unwrap();
    assert!(text.contains("super-secret"), "{text}");
}

#[test]
fn invalid_config_values_are_rejected_without_writing() {
    let sandbox = Sandbox::new();
    assert_success(&sandbox.run(&["config", "set", "llm.timeout_ms", "900"]));
    let path = sandbox.config_path();
    let before = fs::read(&path).unwrap();

    assert_failure(
        &sandbox.run(&["config", "set", "llm.timeout_ms", "20"]),
        "between 100 and 10000",
    );
    assert_eq!(fs::read(&path).unwrap(), before);

    assert_failure(
        &sandbox.run(&["config", "set", "llm.host", "0.0.0.0"]),
        "loopback",
    );
    assert_eq!(fs::read(&path).unwrap(), before);

    assert_failure(
        &sandbox.run(&["config", "set", "asr.quality", "ultra"]),
        "not a valid value",
    );
    assert_eq!(fs::read(&path).unwrap(), before);

    assert_failure(
        &sandbox.run(&["config", "set", "llm.timeou", "900"]),
        "unknown config key",
    );
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn config_unset_clears_optional_keys_only() {
    let sandbox = Sandbox::new();
    assert_success(&sandbox.run(&["config", "set", "audio.device", "mic"]));
    assert_success(&sandbox.run(&["config", "unset", "audio.device"]));
    assert_eq!(
        stdout(&sandbox.run(&["config", "get", "audio.device"])),
        "null\n"
    );

    assert_failure(
        &sandbox.run(&["config", "unset", "llm.timeout_ms"]),
        "required",
    );
    assert_eq!(
        stdout(&sandbox.run(&["config", "get", "llm.timeout_ms"])),
        "1500\n"
    );
}

#[test]
fn config_list_prints_dotted_effective_values() {
    let sandbox = Sandbox::new();
    let output = sandbox.run(&["config", "list"]);
    assert_success(&output);
    let text = stdout(&output);
    for key in [
        "audio.capture_command",
        "asr.quality",
        "llm.timeout_ms",
        "privacy.log_transcripts",
        "tts.quality",
    ] {
        assert!(text.contains(key), "missing {key}:\n{text}");
    }
    assert!(text.contains("llm.timeout_ms"), "{text}");
    assert!(text.contains("= 1500"), "{text}");
}

#[test]
fn legacy_hotkeys_table_is_tolerated_but_not_part_of_the_config_contract() {
    let sandbox = Sandbox::new();
    let path = sandbox.config_path();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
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

    // The old table is ignored, not a startup failure.
    let get = sandbox.run(&["config", "get", "llm.timeout_ms"]);
    assert_success(&get);
    assert_eq!(stdout(&get), "900\n");

    let list = sandbox.run(&["config", "list"]);
    assert_success(&list);
    let text = stdout(&list);
    assert!(!text.contains("hotkeys"), "{text}");

    assert_failure(
        &sandbox.run(&["config", "set", "hotkeys.toggle_dictation", "Super+Space"]),
        "unknown config key",
    );
}

#[test]
fn models_import_links_a_verified_directory_and_verifies_it() {
    let sandbox = Sandbox::new();
    let manifest = write_manifest(sandbox.root.path(), HELLO_SHA256);
    let source = write_source(sandbox.root.path());

    let output = sandbox
        .command()
        .args(["models", "import", "asr-test"])
        .arg(&source)
        .arg("--manifest")
        .arg(&manifest)
        .output()
        .unwrap();
    assert_success(&output);
    assert!(stdout(&output).contains("verified"), "{}", stdout(&output));

    let target = sandbox.models_dir().join("asr-test");
    let metadata = fs::symlink_metadata(&target).unwrap();
    assert!(metadata.file_type().is_symlink());
    assert_eq!(
        fs::canonicalize(fs::read_link(&target).unwrap()).unwrap(),
        fs::canonicalize(&source).unwrap()
    );
    // The source file is referenced, not copied.
    assert_eq!(
        fs::canonicalize(target.join("data.txt")).unwrap(),
        fs::canonicalize(source.join("data.txt")).unwrap()
    );

    let verify = sandbox
        .command()
        .args(["models", "verify", "asr-test", "--manifest"])
        .arg(&manifest)
        .output()
        .unwrap();
    assert_success(&verify);
    assert!(stdout(&verify).contains("PASS asr-test"));

    let list = sandbox
        .command()
        .args(["models", "list", "--verify", "--manifest"])
        .arg(&manifest)
        .output()
        .unwrap();
    assert_success(&list);
    let text = stdout(&list);
    assert!(text.contains("license: Apache-2.0"), "{text}");
    assert!(text.contains("imported, sha256 verified"), "{text}");
    assert!(text.contains("sha256:  verified"), "{text}");
}

#[test]
fn models_import_is_idempotent_for_the_same_source() {
    let sandbox = Sandbox::new();
    let manifest = write_manifest(sandbox.root.path(), HELLO_SHA256);
    let source = write_source(sandbox.root.path());

    for attempt in 0..2 {
        let output = sandbox
            .command()
            .args(["models", "import", "asr-test"])
            .arg(&source)
            .arg("--manifest")
            .arg(&manifest)
            .output()
            .unwrap();
        assert_success(&output);
        if attempt == 1 {
            assert!(
                stdout(&output).contains("already linked"),
                "{}",
                stdout(&output)
            );
        }
    }
    assert!(
        fs::symlink_metadata(sandbox.models_dir().join("asr-test"))
            .unwrap()
            .file_type()
            .is_symlink()
    );
}

#[test]
fn models_import_rejects_a_bad_checksum_without_linking() {
    let sandbox = Sandbox::new();
    let manifest = write_manifest(sandbox.root.path(), CORRUPTED_SHA256);
    let source = write_source(sandbox.root.path());

    let output = sandbox
        .command()
        .args(["models", "import", "asr-test"])
        .arg(&source)
        .arg("--manifest")
        .arg(&manifest)
        .output()
        .unwrap();
    assert_failure(&output, "sha256 is");
    assert!(!sandbox.models_dir().join("asr-test").exists());
    assert!(!sandbox.models_dir().join("asr-test").is_symlink());
}

#[test]
fn models_verify_detects_content_corruption() {
    let sandbox = Sandbox::new();
    let manifest = write_manifest(sandbox.root.path(), HELLO_SHA256);
    let source = write_source(sandbox.root.path());
    let import = sandbox
        .command()
        .args(["models", "import", "asr-test"])
        .arg(&source)
        .arg("--manifest")
        .arg(&manifest)
        .output()
        .unwrap();
    assert_success(&import);

    fs::write(source.join("data.txt"), "jello\n").unwrap();
    let verify = sandbox
        .command()
        .args(["models", "verify", "asr-test", "--manifest"])
        .arg(&manifest)
        .output()
        .unwrap();
    assert_failure(&verify, "sha256 is");
}

#[test]
fn models_import_refuses_to_replace_a_real_directory() {
    let sandbox = Sandbox::new();
    let manifest = write_manifest(sandbox.root.path(), HELLO_SHA256);
    let source = write_source(sandbox.root.path());
    let target = sandbox.models_dir().join("asr-test");
    fs::create_dir_all(&target).unwrap();

    let output = sandbox
        .command()
        .args(["models", "import", "asr-test"])
        .arg(&source)
        .arg("--manifest")
        .arg(&manifest)
        .output()
        .unwrap();
    assert_failure(&output, "real directory");
    assert!(target.is_dir() && !target.is_symlink());
}

#[test]
fn models_list_reports_missing_profiles_and_the_manifest_path() {
    let sandbox = Sandbox::new();
    let manifest = write_manifest(sandbox.root.path(), HELLO_SHA256);
    let output = sandbox
        .command()
        .args(["models", "list", "--manifest"])
        .arg(&manifest)
        .output()
        .unwrap();
    assert_success(&output);
    let text = stdout(&output);
    assert!(text.contains("asr-test  [asr]"), "{text}");
    assert!(text.contains("missing"), "{text}");
}

#[test]
fn models_manifest_can_come_from_the_environment() {
    let sandbox = Sandbox::new();
    let manifest = write_manifest(sandbox.root.path(), HELLO_SHA256);
    let output = sandbox
        .command()
        .args(["models", "list"])
        .env("WRONE_MODELS_MANIFEST", &manifest)
        .output()
        .unwrap();
    assert_success(&output);
    assert!(stdout(&output).contains("asr-test"));
}

#[test]
fn models_import_does_not_create_a_link_for_an_unknown_profile() {
    let sandbox = Sandbox::new();
    let manifest = write_manifest(sandbox.root.path(), HELLO_SHA256);
    let source = write_source(sandbox.root.path());
    let output = sandbox
        .command()
        .args(["models", "import", "nope"])
        .arg(&source)
        .arg("--manifest")
        .arg(&manifest)
        .output()
        .unwrap();
    assert_failure(&output, "unknown model profile");
    assert!(!sandbox.models_dir().join("nope").exists());
}
