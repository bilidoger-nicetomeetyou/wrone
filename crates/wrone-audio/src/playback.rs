use std::io::Read;
use std::process::{Child, ChildStderr, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tempfile::NamedTempFile;
use wrone_foundation::contracts::{AudioBuffer, AudioSink, PlaybackHandle};
use wrone_foundation::{Result, WroneError};

use crate::wav::write_wav;

/// How long a freshly spawned `pw-play` gets to fail before we report
/// playback as started. Missing devices and unusable WAVs exit immediately;
/// a child that is still alive after this window is playing normally.
const PLAYBACK_START_GRACE: Duration = Duration::from_millis(50);
const PLAYBACK_START_POLL: Duration = Duration::from_millis(5);

/// No-op sink for headless tests and `--no-audio` CLI runs.
#[derive(Debug, Default, Clone, Copy)]
pub struct NullSink;

impl AudioSink for NullSink {
    fn play(&self, _audio: &AudioBuffer) -> Result<Box<dyn PlaybackHandle>> {
        Ok(Box::new(NullHandle { playing: false }))
    }

    fn stop(&self) -> Result<()> {
        Ok(())
    }
}

struct NullHandle {
    playing: bool,
}

impl PlaybackHandle for NullHandle {
    fn stop(&mut self) -> Result<()> {
        self.playing = false;
        Ok(())
    }

    fn is_playing(&self) -> bool {
        self.playing
    }
}

/// Plays a synthesized buffer through `pw-play`.
#[derive(Debug, Clone)]
pub struct PwPlaySink {
    child: Arc<Mutex<Option<Child>>>,
    program: Arc<str>,
}

impl Default for PwPlaySink {
    fn default() -> Self {
        Self::new()
    }
}

impl PwPlaySink {
    pub fn new() -> Self {
        Self::with_program("pw-play")
    }

    /// Build a sink for an explicit playback program (tests, packaging).
    pub fn with_program(program: impl Into<Arc<str>>) -> Self {
        Self {
            child: Arc::new(Mutex::new(None)),
            program: program.into(),
        }
    }
}

/// Read the child's stderr after it exited. The pipe is closed at that point,
/// so this cannot block on the playback process itself.
fn read_stderr(stderr: ChildStderr) -> String {
    let mut bytes = Vec::new();
    let _ = stderr.take(16 * 1024).read_to_end(&mut bytes);
    String::from_utf8_lossy(&bytes).into_owned()
}

fn drain_stderr(mut stderr: ChildStderr) {
    let mut sink = std::io::sink();
    let _ = std::io::copy(&mut stderr, &mut sink);
}

impl AudioSink for PwPlaySink {
    fn play(&self, audio: &AudioBuffer) -> Result<Box<dyn PlaybackHandle>> {
        if audio.samples.is_empty() {
            return Err(WroneError::Audio(
                "cannot play an empty audio buffer".into(),
            ));
        }
        self.stop()?;

        let file = NamedTempFile::new()
            .map_err(|err| WroneError::Audio(format!("cannot create playback file: {err}")))?;
        write_wav(file.path(), audio.sample_rate, &audio.samples)?;

        let mut child = Command::new(&*self.program)
            .arg(file.path())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|err| WroneError::Audio(format!("cannot start {}: {err}", self.program)))?;

        // `pw-play` reports a missing device or an invalid WAV by exiting
        // almost immediately. Without this check the pipeline would claim
        // `playing` forever and the user would get silence with no error
        // (W-028 fault injection).
        let mut stderr = child.stderr.take();
        let deadline = Instant::now() + PLAYBACK_START_GRACE;
        let mut exited_successfully = false;
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    let tail = stderr.take().map(read_stderr).unwrap_or_default();
                    if !status.success() {
                        return Err(WroneError::Audio(format!(
                            "{} exited with {status}: {}",
                            self.program,
                            tail.trim()
                        )));
                    }
                    exited_successfully = true;
                    break;
                }
                Ok(None) => {
                    if Instant::now() >= deadline {
                        break;
                    }
                    std::thread::sleep(PLAYBACK_START_POLL);
                }
                Err(err) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(WroneError::Audio(format!(
                        "cannot poll {}: {err}",
                        self.program
                    )));
                }
            }
        }

        if !exited_successfully && let Some(stderr) = stderr {
            // Keep draining a long-running player so a chatty stderr can
            // never fill the pipe and block playback.
            std::thread::Builder::new()
                .name("wrone-pw-play-stderr".into())
                .spawn(move || drain_stderr(stderr))
                .map_err(|err| {
                    WroneError::Audio(format!("cannot spawn pw-play stderr drain: {err}"))
                })?;
        }

        {
            let mut slot = self.child.lock().expect("playback mutex poisoned");
            *slot = Some(child);
        }

        Ok(Box::new(PwPlayHandle {
            child: Arc::clone(&self.child),
            file,
        }))
    }

    fn stop(&self) -> Result<()> {
        let mut slot = self.child.lock().expect("playback mutex poisoned");
        if let Some(mut child) = slot.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        Ok(())
    }
}

struct PwPlayHandle {
    child: Arc<Mutex<Option<Child>>>,
    /// Keep the WAV alive for as long as the child may read it.
    file: NamedTempFile,
}

impl PlaybackHandle for PwPlayHandle {
    fn stop(&mut self) -> Result<()> {
        let mut slot = self.child.lock().expect("playback mutex poisoned");
        if let Some(mut child) = slot.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = self.file.as_file().sync_all();
        Ok(())
    }

    fn is_playing(&self) -> bool {
        let mut slot = self.child.lock().expect("playback mutex poisoned");
        match slot.as_mut() {
            Some(child) => match child.try_wait() {
                Ok(None) => true,
                _ => {
                    *slot = None;
                    false
                }
            },
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    // These tests write a fake `pw-play` and execute it immediately. Running
    // them concurrently can make another test's `spawn` inherit the writer's
    // temporary file handle and fail with ETXTBSY on tmpfs, so serialize the
    // tests that use `fake_player`.
    static FAKE_PLAYER_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn null_sink_reports_not_playing() {
        let sink = NullSink;
        let mut handle = sink
            .play(&AudioBuffer {
                sample_rate: 16_000,
                samples: vec![0.0; 160],
            })
            .unwrap();
        assert!(!handle.is_playing());
        handle.stop().unwrap();
    }

    #[test]
    fn empty_buffer_is_rejected() {
        let sink = PwPlaySink::new();
        assert!(
            sink.play(&AudioBuffer {
                sample_rate: 16_000,
                samples: vec![],
            })
            .is_err()
        );
    }

    fn fake_player(script: &str) -> (tempfile::TempDir, PwPlaySink) {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("pw-play");
        std::fs::write(&program, script).unwrap();
        let mut perms = std::fs::metadata(&program).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&program, perms).unwrap();
        let sink = PwPlaySink::with_program(program.to_str().unwrap());
        (dir, sink)
    }

    fn buffer() -> AudioBuffer {
        AudioBuffer {
            sample_rate: 16_000,
            samples: vec![0.0; 160],
        }
    }

    /// Executing a script immediately after writing it can transiently fail
    /// with ETXTBSY when the test harness forks from another thread. Retry
    /// the spawn window instead of treating the test filesystem race as a
    /// playback bug.
    fn play_with_busy_retry(
        sink: &PwPlaySink,
        audio: &AudioBuffer,
    ) -> Result<Box<dyn PlaybackHandle>> {
        for _ in 0..100 {
            match sink.play(audio) {
                Err(WroneError::Audio(message)) if message.contains("Text file busy") => {
                    std::thread::sleep(Duration::from_millis(2));
                }
                result => return result,
            }
        }
        sink.play(audio)
    }

    #[test]
    fn failing_pw_play_is_reported_instead_of_silent_playback() {
        let _guard = FAKE_PLAYER_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let (_dir, sink) = fake_player("#!/bin/sh\necho 'no such device' >&2\nexit 4\n");
        let err = match play_with_busy_retry(&sink, &buffer()) {
            Ok(_) => panic!("a failing pw-play was reported as successful playback"),
            Err(err) => err,
        };
        let message = err.to_string();
        assert!(message.contains("exited with"), "{message}");
        assert!(message.contains("no such device"), "{message}");
    }

    #[test]
    fn successful_short_pw_play_is_not_an_error() {
        let _guard = FAKE_PLAYER_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let (_dir, sink) = fake_player("#!/bin/sh\nexit 0\n");
        let handle = play_with_busy_retry(&sink, &buffer()).unwrap();
        assert!(!handle.is_playing());
    }

    #[test]
    fn running_pw_play_is_returned_and_can_be_stopped() {
        let _guard = FAKE_PLAYER_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let (_dir, sink) = fake_player("#!/bin/sh\nexec sleep 30\n");
        let mut handle = play_with_busy_retry(&sink, &buffer()).unwrap();
        assert!(handle.is_playing());
        handle.stop().unwrap();
        assert!(!handle.is_playing());
    }
}
