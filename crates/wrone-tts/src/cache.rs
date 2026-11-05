use std::fs;
use std::path::{Path, PathBuf};

use hound::{SampleFormat, WavReader, WavSpec, WavWriter};
use sha2::{Digest, Sha256};
use wrone_foundation::contracts::AudioBuffer;
use wrone_foundation::{Result, WroneError};

/// Content-addressed TTS cache. Cache keys include voice and speed so changing
/// either never returns a stale clip.
#[derive(Debug, Clone)]
pub struct TtsCache {
    dir: PathBuf,
}

impl TtsCache {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn ensure(&self) -> Result<()> {
        fs::create_dir_all(&self.dir)?;
        restrict_dir(&self.dir)?;
        Ok(())
    }

    pub fn key(text: &str, voice: Option<&str>, speed: f32) -> String {
        let mut hasher = Sha256::new();
        hasher.update(text.as_bytes());
        hasher.update(b"\0");
        hasher.update(voice.unwrap_or_default().as_bytes());
        hasher.update(b"\0");
        hasher.update(format!("{speed:.3}").as_bytes());
        format!("{:x}", hasher.finalize())
    }

    pub fn path_for(&self, text: &str, voice: Option<&str>, speed: f32) -> PathBuf {
        self.dir
            .join(format!("{}.wav", Self::key(text, voice, speed)))
    }

    pub fn load(&self, path: &Path) -> Result<Option<AudioBuffer>> {
        if !path.is_file() {
            return Ok(None);
        }
        let mut reader = WavReader::open(path).map_err(|err| {
            WroneError::Tts(format!("cannot open cache {}: {err}", path.display()))
        })?;
        let spec = reader.spec();
        if spec.channels != 1
            || spec.sample_format != SampleFormat::Int
            || spec.bits_per_sample != 16
        {
            return Ok(None);
        }
        let samples = reader
            .samples::<i16>()
            .map(|sample| {
                sample
                    .map(|value| value as f32 / 32_768.0)
                    .map_err(|err| WroneError::Tts(format!("bad cached sample: {err}")))
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Some(AudioBuffer {
            sample_rate: spec.sample_rate,
            samples,
        }))
    }

    pub fn store(&self, path: &Path, audio: &AudioBuffer) -> Result<()> {
        self.ensure()?;
        let tmp = path.with_extension("wav.tmp");
        let spec = WavSpec {
            channels: 1,
            sample_rate: audio.sample_rate,
            bits_per_sample: 16,
            sample_format: SampleFormat::Int,
        };
        {
            let mut writer = WavWriter::create(&tmp, spec)
                .map_err(|err| WroneError::Tts(format!("cannot create cache WAV: {err}")))?;
            for sample in &audio.samples {
                writer
                    .write_sample((sample.clamp(-1.0, 1.0) * 32_767.0).round() as i16)
                    .map_err(|err| WroneError::Tts(format!("cannot write cache WAV: {err}")))?;
            }
            writer
                .finalize()
                .map_err(|err| WroneError::Tts(format!("cannot finalize cache WAV: {err}")))?;
        }
        fs::rename(&tmp, path)?;
        restrict_file(path)?;
        Ok(())
    }
}

#[cfg(unix)]
fn restrict_dir(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let mut perms = fs::metadata(path)?.permissions();
    perms.set_mode(0o700);
    fs::set_permissions(path, perms)?;
    Ok(())
}

#[cfg(not(unix))]
fn restrict_dir(_path: &Path) -> Result<()> {
    Ok(())
}

#[cfg(unix)]
fn restrict_file(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let mut perms = fs::metadata(path)?.permissions();
    perms.set_mode(0o600);
    fs::set_permissions(path, perms)?;
    Ok(())
}

#[cfg(not(unix))]
fn restrict_file(_path: &Path) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_changes_with_voice_and_speed() {
        let a = TtsCache::key("你好", Some("zf_001"), 1.0);
        let b = TtsCache::key("你好", Some("zf_002"), 1.0);
        let c = TtsCache::key("你好", Some("zf_001"), 1.2);
        assert_ne!(a, b);
        assert_ne!(a, c);
    }

    #[test]
    fn stores_and_loads_audio() {
        let dir = tempfile::tempdir().unwrap();
        let cache = TtsCache::new(dir.path());
        let path = cache.path_for("hello", None, 1.0);
        let audio = AudioBuffer {
            sample_rate: 24_000,
            samples: vec![0.1; 2_400],
        };
        cache.store(&path, &audio).unwrap();
        let loaded = cache.load(&path).unwrap().unwrap();
        assert_eq!(loaded.sample_rate, 24_000);
        assert_eq!(loaded.samples.len(), 2_400);
    }

    #[cfg(unix)]
    #[test]
    fn security_cache_files_are_private() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let cache = TtsCache::new(dir.path().join("tts"));
        let path = cache.path_for("secret text", None, 1.0);
        let audio = AudioBuffer {
            sample_rate: 24_000,
            samples: vec![0.1; 240],
        };
        cache.store(&path, &audio).unwrap();
        let dir_mode = fs::metadata(&cache.dir).unwrap().permissions().mode() & 0o777;
        let file_mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(dir_mode, 0o700, "cache dir was {dir_mode:o}");
        assert_eq!(file_mode, 0o600, "cache file was {file_mode:o}");
    }

    #[test]
    fn missing_cache_returns_none() {
        let dir = tempfile::tempdir().unwrap();
        let cache = TtsCache::new(dir.path());
        assert!(
            cache
                .load(&cache.path_for("missing", None, 1.0))
                .unwrap()
                .is_none()
        );
    }
}
