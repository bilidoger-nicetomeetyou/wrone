use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

use tempfile::NamedTempFile;
use wrone_foundation::contracts::{AudioBuffer, AudioSink, PlaybackHandle};
use wrone_foundation::{Result, WroneError};

use crate::wav::write_wav;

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
#[derive(Debug, Default, Clone)]
pub struct PwPlaySink {
    child: Arc<Mutex<Option<Child>>>,
}

impl PwPlaySink {
    pub fn new() -> Self {
        Self::default()
    }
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

        let child = Command::new("pw-play")
            .arg(file.path())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|err| WroneError::Audio(format!("cannot start pw-play: {err}")))?;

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
}
