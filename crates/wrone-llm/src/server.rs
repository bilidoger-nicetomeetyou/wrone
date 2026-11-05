//! Managed `llama-server` sidecar (enabled with the `llama` feature).
//!
//! F-07 requires the model server to stay on the loopback interface with a
//! random port and an API key. This module owns the whole lifecycle:
//!
//! * arguments are passed as an array (no shell string is ever built);
//! * the host is validated to be loopback before spawning;
//! * `--port 0` lets the kernel choose, and the actual port is parsed from the
//!   server's stderr announcement;
//! * `/health` is polled until the model is ready or the startup budget ends;
//! * `Drop` kills and reaps the child so the daemon never leaves an orphan.
//!
//! The API key is generated from `/dev/urandom` when the configuration does not
//! pin one, is redacted from `Debug`, and is never written to logs.

use std::collections::VecDeque;
use std::fmt;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use wrone_foundation::config::LlmConfig;
use wrone_foundation::{Result, WroneError};

/// Default budget for port announcement + first successful health check.
pub const DEFAULT_STARTUP_TIMEOUT: Duration = Duration::from_secs(10);
/// How often `/health` is polled while the model loads.
pub const HEALTH_POLL_INTERVAL: Duration = Duration::from_millis(500);
/// Timeout for one health request; loopback should answer immediately.
const HEALTH_REQUEST_TIMEOUT: Duration = Duration::from_millis(800);
/// Number of stderr lines kept for diagnostics after a crash.
const LOG_TAIL_LINES: usize = 80;

/// Configuration for one `llama-server` child process.
#[derive(Clone)]
pub struct LlamaServerConfig {
    pub binary: PathBuf,
    pub model: PathBuf,
    pub mmproj: Option<PathBuf>,
    pub host: String,
    pub port: u16,
    pub api_key: String,
    pub gpu_layers: u16,
    pub ctx_size: u32,
    pub extra_args: Vec<String>,
    /// Extra environment variables for the child (for example CUDA pinning).
    pub env: Vec<(String, String)>,
    pub startup_timeout: Duration,
}

impl LlamaServerConfig {
    /// Build from `[llm]` config, validating the model and generating a key.
    pub fn from_app_config(config: &LlmConfig) -> Result<Self> {
        let model = config.model.clone().ok_or_else(|| {
            WroneError::ModelMissing(
                "llm.model is not configured; point it at a local .gguf file".into(),
            )
        })?;
        let api_key = match config.api_key.as_deref().map(str::trim) {
            Some(key) if !key.is_empty() => key.to_string(),
            _ => generate_api_key()?,
        };
        Ok(Self {
            binary: config.server_binary.clone(),
            model,
            mmproj: config.mmproj.clone(),
            host: config.host.clone(),
            port: config.port,
            api_key,
            gpu_layers: config.gpu_layers,
            ctx_size: config.ctx_size,
            extra_args: config.extra_args.clone(),
            env: Vec::new(),
            startup_timeout: DEFAULT_STARTUP_TIMEOUT,
        })
    }
}

impl fmt::Debug for LlamaServerConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LlamaServerConfig")
            .field("binary", &self.binary)
            .field("model", &self.model)
            .field("mmproj", &self.mmproj)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("api_key", &"<redacted>")
            .field("gpu_layers", &self.gpu_layers)
            .field("ctx_size", &self.ctx_size)
            .field("extra_args", &self.extra_args)
            .field(
                "env_keys",
                &self.env.iter().map(|(key, _)| key).collect::<Vec<_>>(),
            )
            .field("startup_timeout", &self.startup_timeout)
            .finish()
    }
}

/// Liveness reported by the sidecar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerStatus {
    Running,
    Exited { code: Option<i32>, success: bool },
}

/// A running `llama-server` child.
pub struct LlamaServer {
    child: Child,
    port: u16,
    api_key: String,
    base_url: String,
    log: LogTail,
    exit_status: Option<ExitStatus>,
}

impl LlamaServer {
    /// Spawn the sidecar and wait until `/health` reports ready.
    ///
    /// Every failure path kills and reaps the child before returning, so a
    /// failed startup cannot leave a process holding VRAM.
    pub fn start(config: LlamaServerConfig) -> Result<Self> {
        validate_host(&config.host)?;
        validate_extra_args(&config.extra_args)?;
        if !config.binary.is_file() {
            return Err(WroneError::Llm(format!(
                "llama-server binary not found at {}; set llm.server_binary",
                config.binary.display()
            )));
        }
        if !config.model.is_file() {
            return Err(WroneError::ModelMissing(config.model.display().to_string()));
        }
        if let Some(mmproj) = &config.mmproj
            && !mmproj.is_file()
        {
            return Err(WroneError::ModelMissing(mmproj.display().to_string()));
        }
        if config.api_key.trim().is_empty() {
            return Err(WroneError::Llm(
                "llama-server API key must not be empty (F-07)".into(),
            ));
        }

        let args = build_args(&config);
        let mut child = spawn_with_retry(&config, &args).map_err(|err| {
            WroneError::Llm(format!(
                "cannot start {}: {err}; check llm.server_binary",
                config.binary.display()
            ))
        })?;

        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| WroneError::Llm("llama-server stderr unavailable".into()))?;
        let (mut log, lines) = LogTail::spawn(stderr);
        let pid = child.id();

        match wait_for_ready(&mut child, &lines, &log, config.startup_timeout) {
            Ok(port) => {
                tracing::info!(
                    pid,
                    port,
                    model = %config.model.display(),
                    gpu_layers = config.gpu_layers,
                    "llama-server ready"
                );
                Ok(Self {
                    child,
                    port,
                    api_key: config.api_key.clone(),
                    base_url: format!("http://127.0.0.1:{port}"),
                    log,
                    exit_status: None,
                })
            }
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                log.join();
                Err(err)
            }
        }
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Actual port chosen by the kernel (`--port 0`).
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Base URL bound to the loopback interface.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// API key for the `Authorization: Bearer` header.
    pub fn api_key(&self) -> &str {
        &self.api_key
    }

    /// One-shot health probe.
    pub fn health(&self) -> Result<Health> {
        probe_health(self.port)
    }

    /// Non-blocking liveness check.
    pub fn status(&mut self) -> Result<ServerStatus> {
        if let Some(status) = self.exit_status {
            return Ok(ServerStatus::Exited {
                code: status.code(),
                success: status.success(),
            });
        }
        match self.child.try_wait()? {
            Some(status) => {
                self.exit_status = Some(status);
                Ok(ServerStatus::Exited {
                    code: status.code(),
                    success: status.success(),
                })
            }
            None => Ok(ServerStatus::Running),
        }
    }

    /// Stderr tail (last lines) for diagnostics. Never contains the API key.
    pub fn log_tail(&self) -> String {
        self.log.tail()
    }

    /// Kill and reap the child. Idempotent.
    pub fn shutdown(&mut self) -> Result<()> {
        if self.exit_status.is_none() {
            // `kill` may race with a child that already exited; `wait` below
            // reaps either way.
            let _ = self.child.kill();
            self.exit_status = Some(
                self.child
                    .wait()
                    .map_err(|err| WroneError::Llm(format!("cannot reap llama-server: {err}")))?,
            );
        }
        self.log.join();
        Ok(())
    }
}

impl fmt::Debug for LlamaServer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LlamaServer")
            .field("pid", &self.child.id())
            .field("port", &self.port)
            .field("base_url", &self.base_url)
            .field("api_key", &"<redacted>")
            .finish()
    }
}

impl Drop for LlamaServer {
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}

/// Result of `/health`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Health {
    Ready,
    Loading,
}

/// Wait for the port line, then poll `/health` until the model is ready.
fn wait_for_ready(
    child: &mut Child,
    lines: &Receiver<String>,
    log: &LogTail,
    timeout: Duration,
) -> Result<u16> {
    let deadline = Instant::now() + timeout;
    let mut port = None;
    let mut last_health = String::from("no health response yet");

    loop {
        if let Some(status) = child.try_wait()? {
            return Err(WroneError::Llm(format!(
                "llama-server exited during startup with code {}: {}",
                status
                    .code()
                    .map(|code| code.to_string())
                    .unwrap_or_else(|| "signal".to_string()),
                log.tail().trim()
            )));
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(WroneError::Timeout(format!(
                "llama-server did not become healthy within {} ms ({last_health}): {}",
                timeout.as_millis(),
                log.tail().trim()
            )));
        }

        if port.is_none() {
            match lines.recv_timeout(remaining.min(HEALTH_POLL_INTERVAL)) {
                Ok(line) => {
                    if let Some(found) = parse_listening_port(&line) {
                        port = Some(found);
                    }
                    continue;
                }
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => {
                    // stderr closing means the child is gone; `wait` reaps it
                    // and gives us the real exit code for the message.
                    let status = child.wait()?;
                    return Err(WroneError::Llm(format!(
                        "llama-server exited during startup with code {}: {}",
                        status
                            .code()
                            .map(|code| code.to_string())
                            .unwrap_or_else(|| "signal".to_string()),
                        log.tail().trim()
                    )));
                }
            }
        }

        let port = port.expect("port is set in this branch");
        last_health = match probe_health(port) {
            Ok(Health::Ready) => return Ok(port),
            Ok(Health::Loading) => "health: loading".to_string(),
            Err(err) => format!("health: {err}"),
        };
        std::thread::sleep(
            HEALTH_POLL_INTERVAL.min(deadline.saturating_duration_since(Instant::now())),
        );
    }
}

/// Parse `listening on http://127.0.0.1:38715` from llama-server stderr.
pub fn parse_listening_port(line: &str) -> Option<u16> {
    let rest = line.split("listening on ").nth(1)?.trim();
    let authority = rest.strip_prefix("http://")?.split('/').next()?;
    let port = authority.rsplit(':').next()?;
    port.parse().ok().filter(|port| *port != 0)
}

/// `/health` is exempt from auth inside llama-server, so the startup probe
/// never sends the key (keeping it out of any health-path crash log).
fn probe_health(port: u16) -> Result<Health> {
    let (status, body) = http_get(port, "/health")?;
    match status {
        200 if body.contains("\"status\":\"ok\"") => Ok(Health::Ready),
        200 => Err(WroneError::Llm(format!(
            "unexpected /health payload: {}",
            body.chars().take(160).collect::<String>()
        ))),
        503 => Ok(Health::Loading),
        other => Err(WroneError::Llm(format!("/health returned HTTP {other}"))),
    }
}

/// Minimal HTTP/1.1 GET for loopback health checks.
///
/// This deliberately avoids pulling the async HTTP client into the process
/// lifecycle: starting the sidecar must work before the Tokio runtime exists.
fn http_get(port: u16, path: &str) -> Result<(u16, String)> {
    let addr = SocketAddr::new(IpAddr::from([127, 0, 0, 1]), port);
    let mut stream = TcpStream::connect_timeout(&addr, HEALTH_REQUEST_TIMEOUT)
        .map_err(|err| WroneError::Llm(format!("cannot reach llama-server on {addr}: {err}")))?;
    stream.set_read_timeout(Some(HEALTH_REQUEST_TIMEOUT)).ok();
    stream.set_write_timeout(Some(HEALTH_REQUEST_TIMEOUT)).ok();
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    )?;
    let mut response = Vec::new();
    stream.read_to_end(&mut response)?;
    let text = String::from_utf8_lossy(&response);
    let status_line = text.lines().next().unwrap_or_default();
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(|| {
            WroneError::Llm(format!(
                "{path} returned an unparsable response: {status_line:?}"
            ))
        })?;
    let body = text
        .split_once("\r\n\r\n")
        .map(|(_, body)| body.to_string())
        .unwrap_or_default();
    Ok((status, body))
}

/// Spawn the sidecar, retrying the transient `ETXTBSY` race that occurs when a
/// test harness forks while another thread is still writing an executable
/// script. Real deployments never rewrite a running binary, so this is a
/// no-op there.
fn spawn_with_retry(config: &LlamaServerConfig, args: &[String]) -> std::io::Result<Child> {
    const ETXTBSY: i32 = 26;
    let mut attempt = 0;
    loop {
        let result = Command::new(&config.binary)
            .args(args)
            .envs(config.env.iter().map(|(key, value)| (key, value)))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn();
        match result {
            Err(err) if err.raw_os_error() == Some(ETXTBSY) && attempt < 20 => {
                attempt += 1;
                std::thread::sleep(Duration::from_millis(25));
            }
            other => return other,
        }
    }
}

fn build_args(config: &LlamaServerConfig) -> Vec<String> {
    let mut args = vec![
        "--host".to_string(),
        "127.0.0.1".to_string(),
        "--port".to_string(),
        config.port.to_string(),
        "--api-key".to_string(),
        config.api_key.clone(),
        "--model".to_string(),
        config.model.display().to_string(),
        "--n-gpu-layers".to_string(),
        config.gpu_layers.to_string(),
        "--ctx-size".to_string(),
        config.ctx_size.to_string(),
        "--no-webui".to_string(),
    ];
    if let Some(mmproj) = &config.mmproj {
        args.push("--mmproj".to_string());
        args.push(mmproj.display().to_string());
    }
    args.extend(config.extra_args.iter().cloned());
    args
}

fn validate_host(host: &str) -> Result<()> {
    let normalized = host.trim().to_ascii_lowercase();
    if normalized == "localhost" {
        return Ok(());
    }
    match normalized.parse::<IpAddr>() {
        Ok(ip) if ip.is_loopback() => Ok(()),
        _ => Err(WroneError::Llm(format!(
            "llama-server must bind to a loopback address (F-07), got `{host}`"
        ))),
    }
}

/// Reject arguments that could override the security-critical flags.
fn validate_extra_args(args: &[String]) -> Result<()> {
    const RESERVED: &[&str] = &[
        "--host",
        "--port",
        "--api-key",
        "--api-key-file",
        "--model",
        "--mmproj",
        "--no-webui",
        "--webui",
    ];
    for arg in args {
        if arg.is_empty() {
            return Err(WroneError::Llm(
                "llm.extra_args must not contain empty strings".into(),
            ));
        }
        if arg.chars().any(char::is_control) {
            return Err(WroneError::Llm(format!(
                "llm.extra_args contains control characters: {arg:?}"
            )));
        }
        if arg.contains("..") {
            return Err(WroneError::Llm(format!(
                "llm.extra_args must not contain `..`: {arg}"
            )));
        }
        let flag = arg.split('=').next().unwrap_or(arg);
        if RESERVED.contains(&flag) {
            return Err(WroneError::Llm(format!(
                "llm.extra_args must not override {flag} (F-07)"
            )));
        }
    }
    Ok(())
}

/// 128-bit key from the kernel CSPRNG, rendered as 32 hex characters.
fn generate_api_key() -> Result<String> {
    let mut bytes = [0_u8; 16];
    let mut source = std::fs::File::open("/dev/urandom")
        .map_err(|err| WroneError::Llm(format!("cannot read /dev/urandom: {err}")))?;
    source
        .read_exact(&mut bytes)
        .map_err(|err| WroneError::Llm(format!("cannot read /dev/urandom: {err}")))?;
    let mut key = String::with_capacity(32);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(key, "{byte:02x}");
    }
    Ok(key)
}

/// Drains stderr so a chatty server cannot block, and forwards lines to the
/// startup loop. Only the tail is retained (F-03: no transcripts/prompt logs).
struct LogTail {
    tail: Arc<Mutex<VecDeque<String>>>,
    handle: Option<JoinHandle<()>>,
}

impl LogTail {
    fn spawn(pipe: std::process::ChildStderr) -> (Self, Receiver<String>) {
        let (tx, rx) = channel();
        let tail = Arc::new(Mutex::new(VecDeque::with_capacity(LOG_TAIL_LINES)));
        let thread_tail = Arc::clone(&tail);
        let handle = std::thread::spawn(move || {
            for line in BufReader::new(pipe).lines() {
                let Ok(line) = line else { break };
                if let Ok(mut guard) = thread_tail.lock() {
                    guard.push_back(line.clone());
                    while guard.len() > LOG_TAIL_LINES {
                        guard.pop_front();
                    }
                }
                if tx.send(line).is_err() {
                    // Startup finished and the receiver was dropped; keep
                    // draining so the child never blocks on a full pipe.
                }
            }
        });
        (
            Self {
                tail,
                handle: Some(handle),
            },
            rx,
        )
    }

    fn tail(&self) -> String {
        self.tail
            .lock()
            .map(|guard| guard.iter().cloned().collect::<Vec<_>>().join("\n"))
            .unwrap_or_default()
    }

    fn join(&mut self) {
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    const FAKE_SERVER: &str = r#"#!/usr/bin/env python3
import http.server
import os
import sys
import time

args = sys.argv[1:]
port = 0
key = ""
for i, arg in enumerate(args):
    if arg == "--port" and i + 1 < len(args):
        port = int(args[i + 1])
    if arg == "--api-key" and i + 1 < len(args):
        key = args[i + 1]

mode = os.environ.get("FAKE_LLAMA_MODE", "ready")
if mode == "crash":
    print("failed to load model: bad magic", file=sys.stderr, flush=True)
    sys.exit(3)
if mode == "silent":
    time.sleep(600)

class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path == "/health":
            if mode == "loading-once" and not Handler.served:
                Handler.served = True
                self.send_response(503)
                self.end_headers()
                self.wfile.write(b'{"status":"loading"}')
                return
            self.send_response(200)
            self.end_headers()
            self.wfile.write(b'{"status":"ok"}')
            return
        auth = self.headers.get("Authorization", "")
        if self.path.startswith("/v1/") and auth != "Bearer " + key:
            self.send_response(401)
            self.end_headers()
            self.wfile.write(b'{"error":"unauthorized"}')
            return
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b'{"data":[]}')

    def log_message(self, *args):
        pass

Handler.served = False
server = http.server.ThreadingHTTPServer(("127.0.0.1", port), Handler)
print("listening on http://127.0.0.1:%d" % server.server_port, file=sys.stderr, flush=True)
server.serve_forever()
"#;

    fn fake_server(dir: &std::path::Path) -> PathBuf {
        let path = dir.join("fake-llama-server");
        std::fs::write(&path, FAKE_SERVER).unwrap();
        let mut perms = std::fs::metadata(&path).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&path, perms).unwrap();
        path
    }

    fn config(dir: &std::path::Path, binary: PathBuf) -> LlamaServerConfig {
        let model = dir.join("model.gguf");
        std::fs::write(&model, b"not a real model").unwrap();
        LlamaServerConfig {
            binary,
            model,
            mmproj: None,
            host: "127.0.0.1".into(),
            port: 0,
            api_key: "unit-test-key".into(),
            gpu_layers: 0,
            ctx_size: 4096,
            extra_args: Vec::new(),
            env: Vec::new(),
            startup_timeout: Duration::from_secs(5),
        }
    }

    fn http_request(port: u16, path: &str, auth: Option<&str>) -> (u16, String) {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect fake server");
        let auth = auth
            .map(|key| format!("Authorization: Bearer {key}\r\n"))
            .unwrap_or_default();
        write!(
            stream,
            "GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n{auth}Connection: close\r\n\r\n"
        )
        .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        let status = response
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|code| code.parse().ok())
            .unwrap();
        (status, response)
    }

    #[test]
    fn starts_on_a_random_port_and_stops_cleanly() {
        let tmp = tempfile::tempdir().unwrap();
        let mut server = LlamaServer::start(config(tmp.path(), fake_server(tmp.path()))).unwrap();
        assert_ne!(server.port(), 0);
        assert!(server.base_url().starts_with("http://127.0.0.1:"));
        assert_eq!(server.health().unwrap(), Health::Ready);
        assert_eq!(server.status().unwrap(), ServerStatus::Running);

        let port = server.port();
        let (status, _) = http_request(port, "/v1/models", None);
        assert_eq!(status, 401, "the API key must be required");
        let (status, _) = http_request(port, "/v1/models", Some(server.api_key()));
        assert_eq!(status, 200);

        let pid = server.pid();
        drop(server);
        assert!(
            !std::path::Path::new(&format!("/proc/{pid}")).exists(),
            "llama-server child was not reaped"
        );
    }

    #[test]
    fn polls_health_until_ready() {
        let tmp = tempfile::tempdir().unwrap();
        // Force the loading branch for this test via the child environment.
        let mut config = config(tmp.path(), fake_server(tmp.path()));
        config.startup_timeout = Duration::from_secs(5);
        config
            .env
            .push(("FAKE_LLAMA_MODE".into(), "loading-once".into()));
        let started = Instant::now();
        let server = LlamaServer::start(config).unwrap();
        assert!(started.elapsed() >= HEALTH_POLL_INTERVAL);
        assert_eq!(server.health().unwrap(), Health::Ready);
    }

    #[test]
    fn security_rejects_non_loopback_host() {
        let tmp = tempfile::tempdir().unwrap();
        let mut config = config(tmp.path(), fake_server(tmp.path()));
        config.host = "0.0.0.0".into();
        let err = LlamaServer::start(config).unwrap_err();
        assert!(err.to_string().contains("loopback"), "{err}");
    }

    #[test]
    fn reports_a_missing_binary() {
        let tmp = tempfile::tempdir().unwrap();
        let mut config = config(tmp.path(), tmp.path().join("does-not-exist"));
        config.startup_timeout = Duration::from_millis(300);
        let err = LlamaServer::start(config).unwrap_err();
        assert!(err.to_string().contains("not found"), "{err}");
    }

    #[test]
    fn reports_a_missing_model() {
        let tmp = tempfile::tempdir().unwrap();
        let mut config = config(tmp.path(), fake_server(tmp.path()));
        config.model = tmp.path().join("missing.gguf");
        let err = LlamaServer::start(config).unwrap_err();
        assert!(matches!(err, WroneError::ModelMissing(_)), "{err}");
    }

    #[test]
    fn rejects_unsafe_extra_args() {
        for arg in ["--host=0.0.0.0", "--api-key", "../escape", "bad\narg"] {
            let mut args = vec![arg.to_string()];
            let err = validate_extra_args(&args).unwrap_err();
            assert!(err.to_string().contains("extra_args"), "{err}");
            args.clear();
        }
        validate_extra_args(&["--threads".into(), "4".into()]).unwrap();
    }

    #[test]
    fn crash_during_startup_reports_log_tail() {
        let tmp = tempfile::tempdir().unwrap();
        let mut config = config(tmp.path(), fake_server(tmp.path()));
        config.env.push(("FAKE_LLAMA_MODE".into(), "crash".into()));
        let err = LlamaServer::start(config).unwrap_err();
        let message = err.to_string();
        assert!(message.contains("code 3"), "{message}");
        assert!(message.contains("failed to load model"), "{message}");
    }

    #[test]
    fn startup_timeout_is_enforced_and_child_is_reaped() {
        let tmp = tempfile::tempdir().unwrap();
        let mut config = config(tmp.path(), fake_server(tmp.path()));
        config.startup_timeout = Duration::from_millis(700);
        config.env.push(("FAKE_LLAMA_MODE".into(), "silent".into()));
        let started = Instant::now();
        let err = LlamaServer::start(config).unwrap_err();
        assert!(matches!(err, WroneError::Timeout(_)), "{err}");
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn security_debug_output_redacts_the_api_key() {
        let tmp = tempfile::tempdir().unwrap();
        let config = config(tmp.path(), fake_server(tmp.path()));
        let rendered = format!("{config:?}");
        assert!(!rendered.contains("unit-test-key"));
        assert!(rendered.contains("<redacted>"));
    }

    #[test]
    fn parses_listening_lines() {
        assert_eq!(
            parse_listening_port(
                "0.00.951.926 I srv  server_on_li: listening on http://127.0.0.1:33375"
            ),
            Some(33375)
        );
        assert_eq!(parse_listening_port("no port here"), None);
        assert_eq!(
            parse_listening_port("listening on http://127.0.0.1:0"),
            None
        );
    }

    #[test]
    fn generated_keys_are_32_hex_chars() {
        let key = generate_api_key().unwrap();
        assert_eq!(key.len(), 32);
        assert!(key.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(key, generate_api_key().unwrap());
    }

    #[test]
    fn build_args_pins_loopback_and_security_flags() {
        let tmp = tempfile::tempdir().unwrap();
        let config = config(tmp.path(), fake_server(tmp.path()));
        let args = build_args(&config);
        let find = |needle: &str| args.iter().position(|arg| arg == needle);
        assert_eq!(args[find("--host").unwrap() + 1], "127.0.0.1");
        assert_eq!(args[find("--port").unwrap() + 1], "0");
        assert!(find("--no-webui").is_some());
        assert_eq!(args[find("--ctx-size").unwrap() + 1], "4096");
        assert!(args.contains(&config.api_key));
    }
}
