use std::path::{Path, PathBuf};

use hound::{SampleFormat, WavReader};
use wrone_foundation::contracts::{AudioChunk, AudioSource};
use wrone_foundation::{Result, WroneError};

/// Deterministic WAV file source used by tests and `wrone-cli transcribe`.
pub struct WavSource {
    path: PathBuf,
    sample_rate: u32,
    samples: Vec<f32>,
    cursor: usize,
    chunk_samples: usize,
}

impl WavSource {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        let mut reader = WavReader::open(&path)
            .map_err(|err| WroneError::Audio(format!("cannot open {}: {err}", path.display())))?;
        let spec = reader.spec();
        if spec.channels != 1 {
            return Err(WroneError::Audio(format!(
                "{} must be mono (got {} channels)",
                path.display(),
                spec.channels
            )));
        }
        if spec.sample_rate == 0 {
            return Err(WroneError::Audio("WAV sample rate is zero".into()));
        }

        let samples = match (spec.sample_format, spec.bits_per_sample) {
            (SampleFormat::Int, 16) => reader
                .samples::<i16>()
                .map(|sample| {
                    sample
                        .map(|value| value as f32 / 32_768.0)
                        .map_err(|err| WroneError::Audio(format!("bad WAV sample: {err}")))
                })
                .collect::<Result<Vec<_>>>()?,
            (SampleFormat::Float, 32) => reader
                .samples::<f32>()
                .map(|sample| {
                    sample.map_err(|err| WroneError::Audio(format!("bad WAV sample: {err}")))
                })
                .collect::<Result<Vec<_>>>()?,
            (format, bits) => {
                return Err(WroneError::Audio(format!(
                    "unsupported WAV format {format:?}/{bits} bits"
                )));
            }
        };

        let chunk_samples = (spec.sample_rate as usize / 50).max(1);
        Ok(Self {
            path,
            sample_rate: spec.sample_rate,
            samples,
            cursor: 0,
            chunk_samples,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn total_samples(&self) -> usize {
        self.samples.len()
    }
}

impl AudioSource for WavSource {
    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn read_chunk(&mut self) -> Result<AudioChunk> {
        if self.cursor >= self.samples.len() {
            return Ok(AudioChunk::empty(self.sample_rate));
        }
        let end = (self.cursor + self.chunk_samples).min(self.samples.len());
        let samples = self.samples[self.cursor..end].to_vec();
        self.cursor = end;
        AudioChunk::new(self.sample_rate, samples)
    }
}

/// Write mono f32 samples as a 16-bit PCM WAV, atomically via a temp file.
pub fn write_wav(path: &Path, sample_rate: u32, samples: &[f32]) -> Result<()> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate,
        bits_per_sample: 16,
        sample_format: SampleFormat::Int,
    };
    let tmp = path.with_extension("wav.tmp");
    {
        let mut writer = hound::WavWriter::create(&tmp, spec)
            .map_err(|err| WroneError::Audio(format!("cannot create WAV: {err}")))?;
        for sample in samples {
            let value = (sample.clamp(-1.0, 1.0) * 32_767.0).round() as i16;
            writer
                .write_sample(value)
                .map_err(|err| WroneError::Audio(format!("cannot write WAV: {err}")))?;
        }
        writer
            .finalize()
            .map_err(|err| WroneError::Audio(format!("cannot finalize WAV: {err}")))?;
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Utility used by `wrone-cli` to inspect a WAV without decoding it.
pub fn wav_duration_ms(path: &Path) -> Result<u64> {
    let reader = WavReader::open(path)
        .map_err(|err| WroneError::Audio(format!("cannot open {}: {err}", path.display())))?;
    let spec = reader.spec();
    if spec.sample_rate == 0 || spec.channels == 0 {
        return Ok(0);
    }
    let frames = u64::from(reader.len()) / u64::from(spec.channels);
    Ok(frames * 1_000 / u64::from(spec.sample_rate))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_source_round_trips_samples() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fixture.wav");
        let samples: Vec<f32> = (0..1600).map(|i| ((i as f32 / 16.0).sin()) * 0.5).collect();
        write_wav(&path, 16_000, &samples).unwrap();

        let mut source = WavSource::open(&path).unwrap();
        assert_eq!(source.sample_rate(), 16_000);
        assert_eq!(source.total_samples(), samples.len());
        let mut received = Vec::new();
        loop {
            let chunk = source.read_chunk().unwrap();
            if chunk.is_empty() {
                break;
            }
            received.extend(chunk.samples);
        }
        assert_eq!(received.len(), samples.len());
        assert!(wav_duration_ms(&path).unwrap() >= 99);
    }

    #[test]
    fn rejects_stereo_input() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stereo.wav");
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 16_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(&path, spec).unwrap();
        writer.write_sample(0_i16).unwrap();
        writer.write_sample(0_i16).unwrap();
        writer.finalize().unwrap();
        assert!(WavSource::open(&path).is_err());
    }

    #[test]
    fn rejects_missing_file() {
        assert!(WavSource::open("/definitely/missing.wav").is_err());
    }

    #[test]
    fn rejects_truncated_wav_payload() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("truncated.wav");
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&100u32.to_le_bytes());
        bytes.extend_from_slice(b"WAVE");
        bytes.extend_from_slice(b"fmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&16_000u32.to_le_bytes());
        bytes.extend_from_slice(&32_000u32.to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&1_000u32.to_le_bytes());
        bytes.extend_from_slice(&[0u8; 10]);
        std::fs::write(&path, bytes).unwrap();
        assert!(WavSource::open(&path).is_err());
    }
}
