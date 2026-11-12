#![cfg(unix)]

//! End-to-end tests for `wrone config` and `wrone models`.
//!
//! Every test runs the real binary against an isolated XDG sandbox, so the
//! developer's own configuration and model directory are never touched.

use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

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

fn write_download_manifest(dir: &Path, base_url: &str, sha256: &str) -> PathBuf {
    let path = dir.join("models-download.toml");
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
download_base_url = "{base_url}"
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

/// Loopback HTTP fixture for `models download`.
///
/// The server supports `Range: bytes=N-` so the resume path is exercised
/// without touching the network. It records request lines and Range headers
/// for assertions.
struct FixtureServer {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    requests: Arc<Mutex<Vec<String>>>,
    handle: Option<thread::JoinHandle<()>>,
}

impl FixtureServer {
    fn new(files: &[(&'static str, &'static [u8])]) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let requests = Arc::new(Mutex::new(Vec::new()));

        let files: HashMap<String, Vec<u8>> = files
            .iter()
            .map(|(path, body)| (path.trim_start_matches('/').to_string(), body.to_vec()))
            .collect();
        let files = Arc::new(files);
        let stop_thread = Arc::clone(&stop);
        let requests_thread = Arc::clone(&requests);
        let handle = thread::spawn(move || {
            while !stop_thread.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        serve_fixture(&mut stream, &files, &requests_thread);
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        Self {
            addr,
            stop,
            requests,
            handle: Some(handle),
        }
    }

    fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }
}

impl Drop for FixtureServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect(self.addr);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn serve_fixture(
    stream: &mut TcpStream,
    files: &HashMap<String, Vec<u8>>,
    requests: &Mutex<Vec<String>>,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let mut request = Vec::new();
    let mut buffer = [0u8; 4096];
    loop {
        match stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => {
                request.extend_from_slice(&buffer[..read]);
                if request.windows(4).any(|window| window == b"\r\n\r\n") {
                    break;
                }
            }
            Err(_) => return,
        }
    }
    let text = String::from_utf8_lossy(&request);
    let mut lines = text.lines();
    let request_line = lines.next().unwrap_or_default().to_string();
    let path = request_line
        .split_whitespace()
        .nth(1)
        .unwrap_or("/")
        .to_string();
    let range = lines
        .find_map(|line| line.strip_prefix("Range:").map(str::trim))
        .map(str::to_string);

    requests
        .lock()
        .unwrap()
        .push(format!("{request_line} range={range:?}"));

    let Some(body) = files.get(path.trim_start_matches('/')) else {
        let _ = stream
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return;
    };

    let start = range
        .as_deref()
        .and_then(|value| value.strip_prefix("bytes="))
        .and_then(|value| value.split('-').next())
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    if start >= body.len() {
        let _ = stream.write_all(
            b"HTTP/1.1 416 Range Not Satisfiable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
        return;
    }
    let slice = &body[start..];
    let status = if start == 0 {
        "200 OK"
    } else {
        "206 Partial Content"
    };
    let content_range = if start == 0 {
        String::new()
    } else {
        format!(
            "Content-Range: bytes {start}-{}/{}\r\n",
            body.len() - 1,
            body.len()
        )
    };
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\n{content_range}Connection: close\r\n\r\n",
        slice.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(slice);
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

#[test]
fn models_bundle_create_verify_and_import_roundtrip() {
    let sandbox = Sandbox::new();
    let manifest = write_manifest(sandbox.root.path(), HELLO_SHA256);
    let source = write_source(sandbox.root.path());
    let bundle = sandbox.root.path().join("asr-test.bundle");
    let license = sandbox.root.path().join("LICENSE-source.txt");
    fs::write(&license, "Apache License 2.0\n\nfixture license text\n").unwrap();

    let create = sandbox
        .command()
        .args(["models", "bundle", "create", "asr-test"])
        .arg("--source")
        .arg(&source)
        .arg("--output")
        .arg(&bundle)
        .arg("--license-file")
        .arg(&license)
        .arg("--manifest")
        .arg(&manifest)
        .output()
        .unwrap();
    assert_success(&create);
    assert!(
        stdout(&create).contains("bundle created"),
        "{}",
        stdout(&create)
    );
    assert!(bundle.join("bundle.toml").is_file());
    assert_eq!(
        fs::read_to_string(bundle.join("LICENSE.txt")).unwrap(),
        "Apache License 2.0\n\nfixture license text\n"
    );
    assert!(bundle.join("SHA256SUMS").is_file());
    assert_eq!(fs::read(bundle.join("files/data.txt")).unwrap(), b"hello\n");
    let bundle_manifest = fs::read_to_string(bundle.join("bundle.toml")).unwrap();
    assert!(bundle_manifest.contains("license = \"Apache-2.0\""));
    assert!(bundle_manifest.contains("wrone.model-bundle.v1"));

    let verify = sandbox
        .command()
        .args(["models", "bundle", "verify"])
        .arg(&bundle)
        .output()
        .unwrap();
    assert_success(&verify);
    let verify_text = stdout(&verify);
    assert!(verify_text.contains("PASS asr-test"), "{verify_text}");
    assert!(verify_text.contains("license: Apache-2.0"), "{verify_text}");

    let import = sandbox
        .command()
        .args(["models", "bundle", "import"])
        .arg(&bundle)
        .output()
        .unwrap();
    assert_success(&import);
    let target = sandbox.models_dir().join("asr-test");
    assert!(
        fs::symlink_metadata(&target)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(
        fs::canonicalize(&target).unwrap(),
        fs::canonicalize(bundle.join("files")).unwrap()
    );

    let check = sandbox
        .command()
        .args(["models", "verify", "asr-test", "--manifest"])
        .arg(&manifest)
        .output()
        .unwrap();
    assert_success(&check);
    assert!(stdout(&check).contains("PASS asr-test"));
}

#[test]
fn models_bundle_verify_rejects_tampering_and_symlinks() {
    let sandbox = Sandbox::new();
    let manifest = write_manifest(sandbox.root.path(), HELLO_SHA256);
    let source = write_source(sandbox.root.path());
    let bundle = sandbox.root.path().join("asr-test.bundle");
    let create = sandbox
        .command()
        .args(["models", "bundle", "create", "asr-test"])
        .arg("--source")
        .arg(&source)
        .arg("--output")
        .arg(&bundle)
        .arg("--manifest")
        .arg(&manifest)
        .output()
        .unwrap();
    assert_success(&create);

    fs::write(bundle.join("files/data.txt"), "jello\n").unwrap();
    let verify = sandbox
        .command()
        .args(["models", "bundle", "verify"])
        .arg(&bundle)
        .output()
        .unwrap();
    assert_failure(&verify, "sha256");

    // Restore the byte content, then replace the file with a symlink: bundle
    // verification must never follow links outside the bundle.
    fs::write(bundle.join("files/data.txt"), "hello\n").unwrap();
    fs::remove_file(bundle.join("files/data.txt")).unwrap();
    std::os::unix::fs::symlink(source.join("data.txt"), bundle.join("files/data.txt")).unwrap();
    let verify = sandbox
        .command()
        .args(["models", "bundle", "verify"])
        .arg(&bundle)
        .output()
        .unwrap();
    assert_failure(&verify, "symlink");
}

#[test]
fn models_download_verifies_and_installs_a_complete_directory() {
    let server = FixtureServer::new(&[("/data.txt", b"hello\n")]);
    let sandbox = Sandbox::new();
    let manifest = write_download_manifest(sandbox.root.path(), &server.base_url(), HELLO_SHA256);

    let download = sandbox
        .command()
        .args(["models", "download", "asr-test", "--manifest"])
        .arg(&manifest)
        .output()
        .unwrap();
    assert_success(&download);
    let text = stdout(&download);
    assert!(text.contains("license: Apache-2.0"), "{text}");
    assert!(text.contains("PASS asr-test"), "{text}");

    let target = sandbox.models_dir().join("asr-test");
    assert!(target.is_dir());
    assert!(
        !fs::symlink_metadata(&target)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(fs::read(target.join("data.txt")).unwrap(), b"hello\n");
    assert!(target.join("download.json").is_file());
    assert!(!sandbox.models_dir().join(".downloads/asr-test").exists());

    let verify = sandbox
        .command()
        .args(["models", "verify", "asr-test", "--manifest"])
        .arg(&manifest)
        .output()
        .unwrap();
    assert_success(&verify);
}

#[test]
fn models_download_resumes_a_partial_file_with_an_http_range() {
    let server = FixtureServer::new(&[("/data.txt", b"hello\n")]);
    let sandbox = Sandbox::new();
    let manifest = write_download_manifest(sandbox.root.path(), &server.base_url(), HELLO_SHA256);

    let staging = sandbox.models_dir().join(".downloads/asr-test");
    fs::create_dir_all(&staging).unwrap();
    fs::write(staging.join("data.txt"), b"hel").unwrap();

    let download = sandbox
        .command()
        .args(["models", "download", "asr-test", "--manifest"])
        .arg(&manifest)
        .output()
        .unwrap();
    assert_success(&download);
    assert_eq!(
        fs::read(sandbox.models_dir().join("asr-test/data.txt")).unwrap(),
        b"hello\n"
    );
    let requests = server.requests();
    assert!(
        requests
            .iter()
            .any(|line| line.contains("range=Some(\"bytes=3-\")")),
        "resume did not request the missing range: {requests:?}"
    );
}

#[test]
fn models_download_rejects_a_bad_hash_and_cleans_staging() {
    let server = FixtureServer::new(&[("/data.txt", b"hello\n")]);
    let sandbox = Sandbox::new();
    let manifest =
        write_download_manifest(sandbox.root.path(), &server.base_url(), CORRUPTED_SHA256);

    let download = sandbox
        .command()
        .args(["models", "download", "asr-test", "--manifest"])
        .arg(&manifest)
        .output()
        .unwrap();
    assert_failure(&download, "sha256");
    assert!(!sandbox.models_dir().join("asr-test").exists());
    assert!(!sandbox.models_dir().join(".downloads/asr-test").exists());
}

#[test]
fn models_download_rejects_a_plaintext_remote_base_before_running_curl() {
    let sandbox = Sandbox::new();
    let manifest = write_download_manifest(
        sandbox.root.path(),
        "http://example.invalid/models",
        HELLO_SHA256,
    );

    let download = sandbox
        .command()
        .args(["models", "download", "asr-test", "--manifest"])
        .arg(&manifest)
        .output()
        .unwrap();
    assert_failure(&download, "HTTPS");
    assert!(!sandbox.models_dir().join("asr-test").exists());
}

#[test]
fn doctor_reports_model_guidance_and_the_download_helper() {
    let sandbox = Sandbox::new();
    let output = sandbox.run(&["doctor"]);
    assert_success(&output);
    let text = stdout(&output);
    assert!(text.contains("next: wrone models list"), "{text}");
    assert!(text.contains("curl"), "{text}");
    assert!(text.contains("models download"), "{text}");
}
