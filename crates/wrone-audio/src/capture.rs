use std::io::{BufReader, Read};
use std::process::{Child, Command, Stdio};

use wrone_foundation::contracts::{AudioChunk, AudioSource};
use wrone_foundation::{Result, WroneError};

/// Live microphone capture through `pw-record`.
pub struct PwRecordSource {
    child: Child,
    reader: BufReader<std::process::ChildStdout>,
    sample_rate: u32,
    samples_per_chunk: usize,
    finished: bool,
}

impl PwRecordSource {
    pub fn start(device: Option<&str>, sample_rate: u32) -> Result<Self> {
        if !(8_000..=48_000).contains(&sample_rate) {
            return Err(WroneError::Audio(format!(
                "unsupported capture sample rate: {sample_rate}"
            )));
        }
        let args = build_pw_record_args(device, sample_rate);
        let mut child = Command::new("pw-record")
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|err| WroneError::Audio(format!("cannot start pw-record: {err}")))?;

        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| WroneError::Audio("pw-record stdout unavailable".into()))?;

        Ok(Self {
            child,
            reader: BufReader::new(stdout),
            sample_rate,
            samples_per_chunk: (sample_rate as usize / 50).max(1), // 20 ms
            finished: false,
        })
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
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
                self.finished = true;
                Ok(AudioChunk::empty(self.sample_rate))
            }
            Err(err) => Err(WroneError::Audio(format!(
                "cannot read pw-record stream: {err}"
            ))),
        }
    }
}

impl Drop for PwRecordSource {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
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
}
