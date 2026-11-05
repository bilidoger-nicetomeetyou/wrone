//! Qwen3-TTS HQ backend through the `llama-tts` executable (ADR-012).
//!
//! One request = one short-lived child process. Text is written to a 0600
//! prompt file inside a private temporary directory instead of argv, the child
//! is killed and reaped on timeout, and stderr is redacted before it reaches a
//! log or an error message (F-03).

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, Command, Stdio};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use hound::{SampleFormat, WavReader};
use tempfile::{Builder, TempDir};
use tracing::{debug, warn};
use wrone_foundation::contracts::{AudioBuffer, TtsRequest};
use wrone_foundation::{Result, WroneError};

use crate::TtsEngine;
use crate::quality::{HqPreflightReport, PreflightCheck};

pub const ENV_HQ_BINARY: &str = "WRONE_TTS_HQ_BINARY";
pub const ENV_HQ_MODEL: &str = "WRONE_TTS_HQ_MODEL";
pub const ENV_HQ_MMPROJ: &str = "WRONE_TTS_HQ_MMPROJ";
pub const ENV_HQ_LANG: &str = "WRONE_TTS_HQ_LANG";
pub const ENV_HQ_TIMEOUT_MS: &str = "WRONE_TTS_HQ_TIMEOUT_MS";
pub const ENV_HQ_MIN_MEMORY_MB: &str = "WRONE_TTS_HQ_MIN_MEMORY_MB";

/// Qwen3-TTS emits 24 kHz mono PCM.
pub const HQ_SAMPLE_RATE: u32 = 24_000;
/// The 0.6B model measured 6.36 GiB peak RSS; require headroom before starting.
pub const DEFAULT_MIN_MEMORY_MB: u64 = 6_800;
/// A 5-character Chinese sentence took 5.36 s of model time and 9.9 s wall.
pub const DEFAULT_TIMEOUT_MS: u64 = 60_000;

/// CPU-only invocation. Full GPU offload was both slower (17 s) and audibly
/// degraded on the 6 GB laptop GPU, so HQ never silently uses the GPU.
pub const CPU_GPU_LAYERS: &str = "0";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HqConfig {
    pub binary: PathBuf,
    pub model: PathBuf,
    pub mmproj: PathBuf,
    /// `auto`, `zh` or `en`. `auto` picks `zh` when the text contains CJK.
    pub language: String,
    pub timeout: Duration,
    pub min_available_memory_mb: u64,
}

impl Default for HqConfig {
    fn default() -> Self {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let default_binary = home
            .as_ref()
            .map(|home| home.join("llama.cpp/App/llama-tts"))
            .filter(|path| path.is_file())
            .unwrap_or_else(|| PathBuf::from("llama-tts"));
        let data_home = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| home.map(|home| home.join(".local/share")))
            .unwrap_or_else(|| PathBuf::from("."));
        let model_dir = data_home.join("wrone/models/tts-qwen3-tts-0.6b");
        Self {
            binary: default_binary,
            model: model_dir.join("Qwen3TTS-0.6B-Q4_K_M.gguf"),
            mmproj: model_dir.join("mmproj-0.6B-f16.gguf"),
            language: "auto".to_string(),
            timeout: Duration::from_millis(DEFAULT_TIMEOUT_MS),
            min_available_memory_mb: DEFAULT_MIN_MEMORY_MB,
        }
    }
}

impl HqConfig {
    /// Read overrides from the environment, rejecting malformed values.
    pub fn from_env() -> Result<Self> {
        let mut config = Self::default();
        if let Some(value) = std::env::var_os(ENV_HQ_BINARY) {
            config.binary = PathBuf::from(value);
        }
        if let Some(value) = std::env::var_os(ENV_HQ_MODEL) {
            config.model = PathBuf::from(value);
        }
        if let Some(value) = std::env::var_os(ENV_HQ_MMPROJ) {
            config.mmproj = PathBuf::from(value);
        }
        if let Ok(value) = std::env::var(ENV_HQ_LANG) {
            config.language = value;
        }
        if let Ok(value) = std::env::var(ENV_HQ_TIMEOUT_MS) {
            let millis: u64 = value.trim().parse().map_err(|_| {
                WroneError::Config(format!(
                    "{ENV_HQ_TIMEOUT_MS} must be an integer, got {value:?}"
                ))
            })?;
            config.timeout = Duration::from_millis(millis);
        }
        if let Ok(value) = std::env::var(ENV_HQ_MIN_MEMORY_MB) {
            config.min_available_memory_mb = value.trim().parse().map_err(|_| {
                WroneError::Config(format!(
                    "{ENV_HQ_MIN_MEMORY_MB} must be an integer, got {value:?}"
                ))
            })?;
        }
        if !(1_000..=300_000).contains(&(config.timeout.as_millis() as u64)) {
            return Err(WroneError::Config(format!(
                "{ENV_HQ_TIMEOUT_MS} must be between 1000 and 300000"
            )));
        }
        if config.min_available_memory_mb == 0 {
            return Err(WroneError::Config(format!(
                "{ENV_HQ_MIN_MEMORY_MB} must be greater than zero"
            )));
        }
        if !matches!(config.language.as_str(), "auto" | "zh" | "en") {
            return Err(WroneError::Config(format!(
                "{ENV_HQ_LANG} must be auto, zh or en"
            )));
        }
        Ok(config)
    }

    pub fn preflight(&self) -> HqPreflightReport {
        let mut checks = Vec::new();
        checks.push(check_binary(&self.binary));
        checks.push(check_file("model", &self.model));
        checks.push(check_file("mmproj", &self.mmproj));

        let available = available_memory_mb();
        let required = self.min_available_memory_mb;
        checks.push(if available >= required {
            PreflightCheck::pass(
                "memory",
                format!("available {available} MiB >= {required} MiB"),
            )
        } else {
            PreflightCheck::fail(
                "memory",
                format!("available {available} MiB < {required} MiB"),
            )
        });

        HqPreflightReport::new(checks, available, required)
    }

    /// Resolve `auto` to the model's supported zh/en hint.
    pub fn resolved_language(&self, text: &str) -> Result<&str> {
        match self.language.as_str() {
            "auto" => Ok(if text.chars().any(is_cjk) { "zh" } else { "en" }),
            "zh" => Ok("zh"),
            "en" => Ok("en"),
            other => Err(WroneError::Config(format!(
                "HQ TTS language must be auto, zh or en, got {other:?}"
            ))),
        }
    }
}

fn check_binary(path: &Path) -> PreflightCheck {
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(err) => {
            return PreflightCheck::fail("binary", format!("{}: {err}", path.display()));
        }
    };
    if !metadata.is_file() {
        return PreflightCheck::fail("binary", format!("{} is not a file", path.display()));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o111 == 0 {
            return PreflightCheck::fail("binary", format!("{} is not executable", path.display()));
        }
    }
    PreflightCheck::pass("binary", path.display().to_string())
}

fn check_file(name: &'static str, path: &Path) -> PreflightCheck {
    if path.is_file() {
        PreflightCheck::pass(name, path.display().to_string())
    } else {
        PreflightCheck::fail(name, format!("missing {}", path.display()))
    }
}

fn process_peak_rss_kb(pid: u32) -> u64 {
    let path = format!("/proc/{pid}/status");
    let Ok(status) = fs::read_to_string(path) else {
        return 0;
    };
    status
        .lines()
        .find_map(|line| {
            let rest = line.strip_prefix("VmHWM:")?;
            rest.split_whitespace().next()?.parse().ok()
        })
        .unwrap_or(0)
}

/// `MemAvailable` from /proc/meminfo. A read failure reports zero so the
/// memory gate fails closed instead of starting a 6.4 GiB child blindly.
pub fn available_memory_mb() -> u64 {
    let text = match fs::read_to_string("/proc/meminfo") {
        Ok(text) => text,
        Err(err) => {
            warn!(error = %err, "cannot read /proc/meminfo");
            return 0;
        }
    };
    text.lines()
        .find_map(|line| {
            let rest = line.strip_prefix("MemAvailable:")?;
            let kib: u64 = rest.split_whitespace().next()?.parse().ok()?;
            Some(kib / 1024)
        })
        .unwrap_or(0)
}

fn is_cjk(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF
    )
}

/// Qwen3-TTS adapter backed by one `llama-tts` process per request.
pub struct LlamaTtsEngine {
    config: HqConfig,
    sample_rate: AtomicU32,
    peak_rss_kb: AtomicU64,
}

impl LlamaTtsEngine {
    pub fn new(config: HqConfig) -> Self {
        Self {
            config,
            sample_rate: AtomicU32::new(HQ_SAMPLE_RATE),
            peak_rss_kb: AtomicU64::new(0),
        }
    }

    /// Peak resident memory observed in the last `llama-tts` child, sampled
    /// from `/proc/<pid>/status`. The parent's own VmHWM excludes the child.
    pub fn last_peak_rss_kb(&self) -> u64 {
        self.peak_rss_kb.load(Ordering::Relaxed)
    }

    pub fn config(&self) -> &HqConfig {
        &self.config
    }

    pub fn preflight(&self) -> HqPreflightReport {
        self.config.preflight()
    }

    pub fn synthesize(&self, request: &TtsRequest) -> Result<AudioBuffer> {
        if request.text.trim().is_empty() {
            return Err(WroneError::Tts("text must not be empty".into()));
        }

        // Fail before spawning a 6.4 GiB child if the machine no longer has
        // room. The report is intentionally cheap (file metadata + meminfo).
        let report = self.config.preflight();
        if !report.is_ready() {
            return Err(WroneError::Tts(format!(
                "high-quality TTS is unavailable: {}",
                report
                    .failure_reason()
                    .unwrap_or_else(|| "preflight failed".to_string())
            )));
        }

        let language = self.config.resolved_language(&request.text)?;
        let workspace = private_workspace()?;
        let prompt = workspace.path().join("prompt.txt");
        write_prompt(&prompt, &request.text)?;
        let output = workspace.path().join("output.wav");

        debug!(
            chars = request.text.chars().count(),
            language, "starting llama-tts"
        );
        self.run(&prompt, &output, language, &request.text)?;

        if !output.is_file() {
            return Err(WroneError::Tts(
                "llama-tts exited successfully but wrote no WAV".into(),
            ));
        }
        let audio = read_wav(&output)?;
        self.sample_rate.store(audio.sample_rate, Ordering::Relaxed);
        debug!(
            chars = request.text.chars().count(),
            duration_ms = audio.duration_ms(),
            "llama-tts finished"
        );
        Ok(audio)
    }

    fn run(&self, prompt: &Path, output: &Path, language: &str, text: &str) -> Result<()> {
        let mut guard = ChildGuard {
            child: spawn_hq(&self.config, prompt, output, language)
                .map_err(|err| WroneError::Tts(format!("cannot start llama-tts: {err}")))?,
            reaped: false,
        };
        let stderr = guard.child.stderr.take().expect("stderr is piped at spawn");
        let reader = std::thread::spawn(move || drain_stderr(stderr));
        let child_pid = guard.child.id();

        let started = Instant::now();
        let mut peak_rss_kb = 0;
        let mut sampled_at = Instant::now();
        let status = loop {
            match guard.child.try_wait() {
                Ok(Some(status)) => {
                    guard.reaped = true;
                    break status;
                }
                Ok(None) => {}
                Err(err) => {
                    return Err(WroneError::Tts(format!("cannot poll llama-tts: {err}")));
                }
            }
            if sampled_at.elapsed() >= Duration::from_millis(100) {
                peak_rss_kb = peak_rss_kb.max(process_peak_rss_kb(child_pid));
                sampled_at = Instant::now();
            }
            if started.elapsed() >= self.config.timeout {
                let _ = guard.child.kill();
                let _ = guard.child.wait();
                guard.reaped = true;
                self.peak_rss_kb.store(peak_rss_kb, Ordering::Relaxed);
                let tail = reader.join().unwrap_or_default();
                let tail = redacted_tail(&tail, text);
                return Err(WroneError::Timeout(format!(
                    "llama-tts exceeded {} ms{}{}",
                    self.config.timeout.as_millis(),
                    if tail.is_empty() { "" } else { "; stderr: " },
                    tail
                )));
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        self.peak_rss_kb.store(peak_rss_kb, Ordering::Relaxed);

        let stderr = reader.join().unwrap_or_default();
        if !stderr.trim().is_empty() {
            debug!(stderr = %redacted_tail(&stderr, text), "llama-tts stderr");
        }
        if !status.success() {
            let tail = redacted_tail(&stderr, text);
            return Err(WroneError::Tts(format!(
                "llama-tts failed with {status}{}{}",
                if tail.is_empty() { "" } else { "; stderr: " },
                tail
            )));
        }
        Ok(())
    }
}

impl TtsEngine for LlamaTtsEngine {
    fn name(&self) -> &str {
        "llama-tts-qwen3"
    }

    fn sample_rate(&self) -> u32 {
        self.sample_rate.load(Ordering::Relaxed)
    }

    fn synthesize(&self, request: &TtsRequest) -> Result<AudioBuffer> {
        Self::synthesize(self, request)
    }
}

struct ChildGuard {
    child: Child,
    reaped: bool,
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if !self.reaped {
            // Every early return must leave no orphan behind.
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn private_workspace() -> Result<TempDir> {
    Builder::new()
        .prefix("wrone-hq-")
        .tempdir_in(std::env::temp_dir())
        .map_err(WroneError::Io)
}

fn write_prompt(path: &Path, text: &str) -> Result<()> {
    let mut file = fs::File::create(path)?;
    file.write_all(text.as_bytes())?;
    file.flush()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

fn spawn_hq(
    config: &HqConfig,
    prompt: &Path,
    output: &Path,
    language: &str,
) -> std::io::Result<Child> {
    const ETXTBSY: i32 = 26;
    let mut attempt = 0;
    loop {
        let result = Command::new(&config.binary)
            .args(["-m"])
            .arg(&config.model)
            .args(["-mm"])
            .arg(&config.mmproj)
            .args(["-ngl", CPU_GPU_LAYERS, "-mmdev", "none", "--tts-lang"])
            .arg(language)
            .args(["-f"])
            .arg(prompt)
            .args(["-o"])
            .arg(output)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn();
        match result {
            Err(err) if err.raw_os_error() == Some(ETXTBSY) && attempt < 20 => {
                attempt += 1;
                std::thread::sleep(Duration::from_millis(10));
            }
            result => return result,
        }
    }
}

/// Keep the last 64 KiB of stderr while draining the pipe completely, so the
/// child can never block on a full stderr buffer.
fn drain_stderr(mut pipe: ChildStderr) -> String {
    const KEEP: usize = 64 * 1024;
    let mut tail = Vec::new();
    let mut buffer = [0_u8; 4096];
    loop {
        match pipe.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => {
                tail.extend_from_slice(&buffer[..read]);
                if tail.len() > KEEP {
                    let excess = tail.len() - KEEP;
                    tail.drain(..excess);
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    String::from_utf8_lossy(&tail).into_owned()
}

/// Never let the spoken text reach a log or a user-visible error (F-03).
fn redacted_tail(stderr: &str, secret: &str) -> String {
    let scrubbed = if secret.is_empty() {
        stderr.to_string()
    } else {
        stderr.replace(secret, "<text>")
    };
    let trimmed = scrubbed.trim();
    let count = trimmed.chars().count();
    if count <= 400 {
        return trimmed.to_string();
    }
    let tail: String = trimmed.chars().skip(count - 400).collect();
    format!("…{tail}")
}

fn read_wav(path: &Path) -> Result<AudioBuffer> {
    let mut reader = WavReader::open(path)
        .map_err(|err| WroneError::Tts(format!("llama-tts wrote an unreadable WAV: {err}")))?;
    let spec = reader.spec();
    if spec.channels != 1 {
        return Err(WroneError::Tts(format!(
            "llama-tts WAV must be mono, got {} channels",
            spec.channels
        )));
    }
    if spec.sample_rate == 0 {
        return Err(WroneError::Tts(
            "llama-tts WAV has a zero sample rate".into(),
        ));
    }

    let parse_error =
        |err: hound::Error| WroneError::Tts(format!("cannot decode llama-tts WAV: {err}"));
    let samples: Vec<f32> = match (spec.sample_format, spec.bits_per_sample) {
        (SampleFormat::Int, 16) => reader
            .samples::<i16>()
            .map(|sample| sample.map(|value| f32::from(value) / 32_768.0))
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(parse_error)?,
        (SampleFormat::Int, 32) => reader
            .samples::<i32>()
            .map(|sample| sample.map(|value| value as f32 / 2_147_483_648.0))
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(parse_error)?,
        (SampleFormat::Float, 32) => reader
            .samples::<f32>()
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(parse_error)?,
        (format, bits) => {
            return Err(WroneError::Tts(format!(
                "unsupported llama-tts WAV format: {format:?} {bits} bit"
            )));
        }
    };
    if samples.is_empty() {
        return Err(WroneError::Tts("llama-tts WAV contains no samples".into()));
    }
    Ok(AudioBuffer {
        sample_rate: spec.sample_rate,
        samples,
    })
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use hound::{WavSpec, WavWriter};

    use super::*;

    fn temp_dir() -> TempDir {
        Builder::new()
            .prefix("wrone-hq-test-")
            .tempdir_in(std::env::temp_dir())
            .unwrap()
    }

    fn write_script(dir: &Path, name: &str, body: &str) -> PathBuf {
        let path = dir.join(name);
        fs::write(&path, body).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    fn write_fixture(path: &Path) {
        let spec = WavSpec {
            channels: 1,
            sample_rate: 24_000,
            bits_per_sample: 16,
            sample_format: SampleFormat::Int,
        };
        let mut writer = WavWriter::create(path, spec).unwrap();
        for index in 0..2_400_i16 {
            writer.write_sample((index % 200) * 100).unwrap();
        }
        writer.finalize().unwrap();
    }

    fn test_config(binary: PathBuf, dir: &Path) -> HqConfig {
        let model = dir.join("model.gguf");
        let mmproj = dir.join("mmproj.gguf");
        fs::write(&model, b"model").unwrap();
        fs::write(&mmproj, b"mmproj").unwrap();
        HqConfig {
            binary,
            model,
            mmproj,
            language: "auto".into(),
            timeout: Duration::from_secs(5),
            min_available_memory_mb: 1,
        }
    }

    #[test]
    fn preflight_reports_missing_model_and_binary() {
        let dir = temp_dir();
        let config = HqConfig {
            binary: dir.path().join("missing-llama-tts"),
            model: dir.path().join("missing.gguf"),
            mmproj: dir.path().join("missing-mmproj.gguf"),
            language: "auto".into(),
            timeout: Duration::from_secs(5),
            min_available_memory_mb: 1,
        };
        let report = config.preflight();
        assert!(!report.is_ready());
        let reason = report.failure_reason().unwrap();
        assert!(reason.contains("binary"));
        assert!(reason.contains("model"));
        assert!(reason.contains("mmproj"));
    }

    #[test]
    fn preflight_rejects_a_non_executable_binary() {
        let dir = temp_dir();
        let binary = dir.path().join("llama-tts");
        fs::write(&binary, "#!/bin/sh\n").unwrap();
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o644)).unwrap();
        let report = test_config(binary, dir.path()).preflight();
        assert!(!report.is_ready());
        assert!(
            report
                .failure_reason()
                .unwrap()
                .contains("is not executable")
        );
    }

    #[test]
    fn preflight_fails_closed_on_memory() {
        let dir = temp_dir();
        let binary = write_script(dir.path(), "llama-tts", "#!/bin/sh\nexit 0\n");
        let mut config = test_config(binary, dir.path());
        config.min_available_memory_mb = u64::MAX;
        let report = config.preflight();
        assert!(!report.is_ready());
        let reason = report.failure_reason().unwrap();
        assert!(reason.contains("memory"));
        assert!(reason.contains("available"));
    }

    #[test]
    fn synthesizes_through_a_prompt_file() {
        let dir = temp_dir();
        let fixture = dir.path().join("fixture.wav");
        write_fixture(&fixture);
        let script = format!(
            r#"#!/usr/bin/env bash
set -eu
argv="$*"
out=""
prompt=""
while [ "$#" -gt 0 ]; do
  case "$1" in
    -o) out="$2"; shift 2 ;;
    -f) prompt="$2"; shift 2 ;;
    *) shift ;;
  esac
done
case "$argv" in *TOP_SECRET_TEXT*) echo "prompt leaked into argv" >&2; exit 9 ;; esac
[ -s "$prompt" ]
grep -q TOP_SECRET_TEXT "$prompt"
cp '{}' "$out"
"#,
            fixture.display()
        );
        let binary = write_script(dir.path(), "llama-tts", &script);
        let engine = LlamaTtsEngine::new(test_config(binary, dir.path()));

        let audio = engine
            .synthesize(&TtsRequest::new("TOP_SECRET_TEXT"))
            .unwrap();
        assert_eq!(audio.sample_rate, 24_000);
        assert_eq!(audio.samples.len(), 2_400);
        assert!(audio.samples.iter().any(|sample| *sample > 0.0));
    }

    #[test]
    fn timeout_kills_and_reaps_the_child() {
        let dir = temp_dir();
        let pid_file = dir.path().join("pid");
        let script = format!(
            r#"#!/usr/bin/env bash
echo $$ > '{}'
echo 'TOP_SECRET_TEXT' >&2
exec sleep 30
"#,
            pid_file.display()
        );
        let binary = write_script(dir.path(), "llama-tts", &script);
        let mut config = test_config(binary, dir.path());
        config.timeout = Duration::from_millis(150);
        let engine = LlamaTtsEngine::new(config);

        let started = Instant::now();
        let error = engine
            .synthesize(&TtsRequest::new("TOP_SECRET_TEXT"))
            .unwrap_err();
        assert!(matches!(error, WroneError::Timeout(_)), "{error}");
        assert!(started.elapsed() < Duration::from_secs(3));
        // The prompt must be redacted even on the timeout path.
        assert!(!error.to_string().contains("TOP_SECRET_TEXT"), "{error}");
        assert!(error.to_string().contains("<text>"), "{error}");

        let pid: u32 = fs::read_to_string(&pid_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let proc_path = format!("/proc/{pid}");
        let deadline = Instant::now() + Duration::from_secs(2);
        while Path::new(&proc_path).exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            !Path::new(&proc_path).exists(),
            "llama-tts child {pid} survived the timeout"
        );
    }

    #[test]
    fn security_failure_diagnostics_are_redacted() {
        let dir = temp_dir();
        let script = r#"#!/usr/bin/env bash
echo 'TOP_SECRET_TEXT' >&2
echo 'model load boom' >&2
exit 3
"#;
        let binary = write_script(dir.path(), "llama-tts", script);
        let engine = LlamaTtsEngine::new(test_config(binary, dir.path()));
        let error = engine
            .synthesize(&TtsRequest::new("TOP_SECRET_TEXT"))
            .unwrap_err();
        let message = error.to_string();
        assert!(message.contains("exit status: 3"), "{message}");
        assert!(message.contains("model load boom"), "{message}");
        assert!(!message.contains("TOP_SECRET_TEXT"), "{message}");
        assert!(message.contains("<text>"), "{message}");
    }

    #[test]
    fn rejects_an_unreadable_wav() {
        let dir = temp_dir();
        let script = r#"#!/usr/bin/env bash
out=""
while [ "$#" -gt 0 ]; do
  case "$1" in
    -o) out="$2"; shift 2 ;;
    *) shift ;;
  esac
done
echo 'not a wav' > "$out"
"#;
        let binary = write_script(dir.path(), "llama-tts", script);
        let engine = LlamaTtsEngine::new(test_config(binary, dir.path()));
        let error = engine.synthesize(&TtsRequest::new("测试")).unwrap_err();
        assert!(error.to_string().contains("unreadable WAV"), "{error}");
    }

    #[test]
    fn language_auto_prefers_zh_for_mixed_text() {
        let dir = temp_dir();
        let binary = write_script(dir.path(), "llama-tts", "#!/bin/sh\nexit 1\n");
        let config = test_config(binary, dir.path());
        assert_eq!(config.resolved_language("hello").unwrap(), "en");
        assert_eq!(config.resolved_language("你好").unwrap(), "zh");
        assert_eq!(config.resolved_language("混合 English").unwrap(), "zh");
        assert!(config.resolved_language("").is_ok());
    }

    #[test]
    fn prompt_file_is_private_and_contains_the_text() {
        let dir = temp_dir();
        let prompt = dir.path().join("prompt.txt");
        write_prompt(&prompt, "机密文本").unwrap();
        assert_eq!(fs::read_to_string(&prompt).unwrap(), "机密文本");
        let mode = fs::metadata(&prompt).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
}
