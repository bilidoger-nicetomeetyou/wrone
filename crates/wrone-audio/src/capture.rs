use std::io::{BufReader, Read};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use wrone_foundation::contracts::{AudioChunk, AudioSource};
use wrone_foundation::{Result, WroneError};

/// Default capture program. Kept as a constant so tests can substitute a
/// script without touching the real microphone.
pub const DEFAULT_CAPTURE_COMMAND: &str = "pw-record";

/// How much of `pw-record`'s stderr is kept for diagnostics.
const STDERR_TAIL_BYTES: usize = 8 * 1024;

/// Live microphone capture through `pw-record`.
pub struct PwRecordSource {
    child: Child,
    reader: BufReader<std::process::ChildStdout>,
    stderr: StderrTail,
    program: String,
    device: Option<String>,
    sample_rate: u32,
    samples_per_chunk: usize,
    finished: bool,
    stop_requested: bool,
    exit_status: Option<ExitStatus>,
}

impl PwRecordSource {
    pub fn start(device: Option<&str>, sample_rate: u32) -> Result<Self> {
        if let Some(device) = device {
            // `pw-record --target` falls back to the default source when the
            // name is unknown; refuse before recording from the wrong mic.
            crate::devices::validate_device(device)?;
        }
        Self::start_with_command(DEFAULT_CAPTURE_COMMAND, device, sample_rate)
    }

    /// Start an explicit capture program (used by tests and packaging).
    pub fn start_with_command(
        program: &str,
        device: Option<&str>,
        sample_rate: u32,
    ) -> Result<Self> {
        if !(8_000..=48_000).contains(&sample_rate) {
            return Err(WroneError::Audio(format!(
                "unsupported capture sample rate: {sample_rate}"
            )));
        }
        let args = build_pw_record_args(device, sample_rate);
        let mut child = spawn_capture(program, &args)
            .map_err(|err| WroneError::Audio(format!("cannot start {program}: {err}")))?;

        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| WroneError::Audio(format!("{program} stdout unavailable")))?;
        let stderr_pipe = child.stderr.take();
        let stderr = StderrTail::spawn(stderr_pipe);

        Ok(Self {
            child,
            reader: BufReader::new(stdout),
            stderr,
            program: program.to_string(),
            device: device.map(str::to_string),
            sample_rate,
            samples_per_chunk: (sample_rate as usize / 50).max(1), // 20 ms
            finished: false,
            stop_requested: false,
            exit_status: None,
        })
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    pub fn device(&self) -> Option<&str> {
        self.device.as_deref()
    }

    /// Stop the capture process and reap it. Safe to call twice.
    pub fn stop(&mut self) -> Result<()> {
        self.stop_requested = true;
        if !self.finished {
            self.finished = true;
            let _ = self.child.kill();
        }
        if self.exit_status.is_none() {
            self.exit_status = Some(self.child.wait().map_err(|err| {
                WroneError::Audio(format!("cannot reap {}: {err}", self.program))
            })?);
        }
        self.stderr.join();
        Ok(())
    }

    fn finish_stream(&mut self) -> Result<()> {
        self.finished = true;
        if self.exit_status.is_none() {
            self.exit_status = Some(self.child.wait().map_err(|err| {
                WroneError::Audio(format!("cannot reap {}: {err}", self.program))
            })?);
        }
        self.stderr.join();
        Ok(())
    }

    fn describe_failure(&self, status: ExitStatus) -> WroneError {
        let device = self.device.as_deref().unwrap_or("<default>");
        let tail = self.stderr.tail();
        let detail = if tail.trim().is_empty() {
            String::new()
        } else {
            format!(": {}", tail.trim())
        };
        WroneError::Audio(format!(
            "{} exited with {} for device {device}{detail}",
            self.program,
            status
                .code()
                .map(|code| format!("code {code}"))
                .unwrap_or_else(|| "a signal".to_string())
        ))
    }
}

/// Spawn the capture child, retrying the transient `ETXTBSY` race that occurs
/// when a test harness forks while another thread is still writing an
/// executable script. Real deployments never rewrite a running binary.
fn spawn_capture(program: &str, args: &[String]) -> std::io::Result<Child> {
    const ETXTBSY: i32 = 26;
    let mut attempt = 0;
    loop {
        let result = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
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

fn build_pw_record_args(device: Option<&str>, sample_rate: u32) -> Vec<String> {
    let mut args = vec![
        "--rate".to_string(),
        sample_rate.to_string(),
        "--channels".to_string(),
        "1".to_string(),
        "--format".to_string(),
        "s16".to_string(),
        "--latency".to_string(),
        "20ms".to_string(),
        "--media-category".to_string(),
        "Capture".to_string(),
        "--media-role".to_string(),
        "Communication".to_string(),
    ];
    if let Some(device) = device {
        args.push("--target".to_string());
        args.push(device.to_string());
    }
    args.push("-".to_string());
    args
}

impl AudioSource for PwRecordSource {
    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn read_chunk(&mut self) -> Result<AudioChunk> {
        if self.finished {
            return Ok(AudioChunk::empty(self.sample_rate));
        }

        let mut raw = vec![0_u8; self.samples_per_chunk * 2];
        match self.reader.read_exact(&mut raw) {
            Ok(()) => Ok(AudioChunk::new(self.sample_rate, s16le_to_f32(&raw))?),
            Err(err) if err.kind() == std::io::ErrorKind::UnexpectedEof => {
                self.finish_stream()?;
                if self.stop_requested {
                    return Ok(AudioChunk::empty(self.sample_rate));
                }
                match self.exit_status {
                    Some(status) if !status.success() => Err(self.describe_failure(status)),
                    _ => Ok(AudioChunk::empty(self.sample_rate)),
                }
            }
            Err(err) => Err(WroneError::Audio(format!(
                "cannot read {} stream: {err}",
                self.program
            ))),
        }
    }
}

impl Drop for PwRecordSource {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

/// Drains stderr on its own thread so a chatty `pw-record` can never block the
/// audio pipe, and keeps the tail for error messages (F-03: no transcripts).
struct StderrTail {
    buffer: Arc<Mutex<Vec<u8>>>,
    handle: Option<JoinHandle<()>>,
}

impl StderrTail {
    fn spawn(pipe: Option<std::process::ChildStderr>) -> Self {
        let buffer = Arc::new(Mutex::new(Vec::new()));
        let handle = pipe.map(|mut pipe| {
            let buffer = Arc::clone(&buffer);
            std::thread::spawn(move || {
                let mut chunk = [0_u8; 512];
                loop {
                    match pipe.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            if let Ok(mut guard) = buffer.lock() {
                                guard.extend_from_slice(&chunk[..n]);
                                let len = guard.len();
                                if len > STDERR_TAIL_BYTES {
                                    let excess = len - STDERR_TAIL_BYTES;
                                    guard.drain(..excess);
                                }
                            }
                        }
                    }
                }
            })
        });
        Self { buffer, handle }
    }

    fn tail(&self) -> String {
        self.buffer
            .lock()
            .map(|guard| String::from_utf8_lossy(&guard).into_owned())
            .unwrap_or_default()
    }

    fn join(&mut self) {
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

pub fn s16le_to_f32(bytes: &[u8]) -> Vec<f32> {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| i16::from_le_bytes(*pair) as f32 / 32_768.0)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn args_are_arrays_and_include_device() {
        let args = build_pw_record_args(Some("alsa_input.usb"), 16_000);
        assert!(args.contains(&"--target".to_string()));
        assert!(args.contains(&"alsa_input.usb".to_string()));
        assert_eq!(args.last().unwrap(), "-");
        assert!(!args.iter().any(|arg| arg.contains(';')));
    }

    #[test]
    fn converts_s16le_to_normalized_f32() {
        let samples = s16le_to_f32(&[0x00, 0x00, 0xFF, 0x7F, 0x00, 0x80]);
        assert!((samples[0] - 0.0).abs() < 1e-6);
        assert!(samples[1] > 0.99);
        assert!((samples[2] + 1.0).abs() < 1e-6);
    }

    #[test]
    fn rejects_bad_sample_rate() {
        assert!(PwRecordSource::start(None, 0).is_err());
    }

    #[cfg(unix)]
    fn fake_capture(dir: &std::path::Path, body: &str) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("fake-pw-record");
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        let mut perms = std::fs::metadata(&path).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&path, perms).unwrap();
        path
    }

    #[cfg(unix)]
    #[test]
    fn failing_capture_reports_device_and_exit_code() {
        let tmp = tempfile::tempdir().unwrap();
        let program = fake_capture(tmp.path(), "echo 'no such device' >&2; exit 7");
        let mut source = PwRecordSource::start_with_command(
            program.to_str().unwrap(),
            Some("bogus-device"),
            16_000,
        )
        .unwrap();
        let err = loop {
            match source.read_chunk() {
                Ok(chunk) if chunk.is_empty() => panic!("expected an error"),
                Ok(_) => continue,
                Err(err) => break err,
            }
        };
        let message = err.to_string();
        assert!(message.contains("bogus-device"), "{message}");
        assert!(message.contains("code 7"), "{message}");
        assert!(message.contains("no such device"), "{message}");
    }

    #[cfg(unix)]
    #[test]
    fn stop_reaps_the_capture_process() {
        let tmp = tempfile::tempdir().unwrap();
        // Emit 20 ms of silence forever.
        let program = fake_capture(tmp.path(), "exec head -c 200000000 /dev/zero");
        let mut source =
            PwRecordSource::start_with_command(program.to_str().unwrap(), None, 16_000).unwrap();
        let chunk = source.read_chunk().unwrap();
        assert_eq!(chunk.samples.len(), 320);
        let pid = source.pid();
        source.stop().unwrap();
        assert!(
            !std::path::Path::new(&format!("/proc/{pid}")).exists(),
            "capture child {pid} was not reaped"
        );
        assert!(source.read_chunk().unwrap().is_empty());
    }
}
