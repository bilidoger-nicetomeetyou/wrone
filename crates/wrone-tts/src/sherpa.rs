//! Kokoro TTS adapter through sherpa-onnx (feature `sherpa`).
//!
//! The multi-language Kokoro model is CPU-only in the bundled sherpa-onnx
//! wheel. We synthesize short segments sequentially so the first audio packet
//! is available quickly; timings are exposed for the W-012 evidence gate.

use std::path::{Path, PathBuf};
use std::time::Instant;

use sherpa_onnx::{
    GenerationConfig, OfflineTts, OfflineTtsConfig, OfflineTtsKokoroModelConfig,
    OfflineTtsModelConfig,
};
use tracing::debug;
use wrone_foundation::contracts::{AudioBuffer, TtsRequest};
use wrone_foundation::{Result, WroneError};

use crate::TtsEngine;
use crate::segment::segment_text;

/// Speaker used for the bundled multi-language Kokoro voice. Speaker 18 is a
/// Chinese female voice that also pronounces English acceptably.
pub const DEFAULT_SPEAKER: i32 = 18;
/// sherpa-onnx/onnxruntime CPU threads. Four was the fastest setting measured.
pub const DEFAULT_THREADS: i32 = 4;

#[derive(Debug, Clone)]
pub struct KokoroModelPaths {
    pub model: PathBuf,
    pub voices: PathBuf,
    pub tokens: PathBuf,
    /// `espeak-ng-data` directory (needed for out-of-lexicon words).
    pub data_dir: Option<PathBuf>,
    /// One or more lexicon files. sherpa-onnx accepts a comma-separated list.
    pub lexicons: Vec<PathBuf>,
}

impl KokoroModelPaths {
    /// Resolve the standard Kokoro v1.1 layout inside `dir`.
    ///
    /// Prefers the fp32 `model.onnx`: on this machine it is ~2.5× faster than
    /// the int8 model (0.56 s vs 1.39 s for “你好”) because the int8 kernel is
    /// not optimized for this CPU.
    pub fn from_model_dir(dir: &Path) -> Result<Self> {
        let model = ["model.onnx", "model.int8.onnx"]
            .into_iter()
            .map(|name| dir.join(name))
            .find(|path| path.is_file())
            .ok_or_else(|| {
                WroneError::ModelMissing(format!(
                    "{} (expected model.onnx or model.int8.onnx)",
                    dir.display()
                ))
            })?;

        // Prefer the US English lexicon over the GB variant; loading both
        // would let the later file override shared words.
        let mut lexicons = Vec::new();
        let us_en = dir.join("lexicon-us-en.txt");
        let gb_en = dir.join("lexicon-gb-en.txt");
        if us_en.is_file() {
            lexicons.push(us_en);
        } else if gb_en.is_file() {
            lexicons.push(gb_en);
        }
        let zh = dir.join("lexicon-zh.txt");
        if zh.is_file() {
            lexicons.push(zh);
        }

        let data_dir = {
            let candidate = dir.join("espeak-ng-data");
            candidate.is_dir().then_some(candidate)
        };

        let paths = Self {
            model,
            voices: dir.join("voices.bin"),
            tokens: dir.join("tokens.txt"),
            data_dir,
            lexicons,
        };
        paths.require_files()?;
        Ok(paths)
    }

    pub fn require_files(&self) -> Result<()> {
        for path in [&self.model, &self.voices, &self.tokens] {
            if !path.is_file() {
                return Err(WroneError::ModelMissing(path.display().to_string()));
            }
        }
        if let Some(data_dir) = &self.data_dir {
            if !data_dir.is_dir() {
                return Err(WroneError::ModelMissing(data_dir.display().to_string()));
            }
        } else {
            return Err(WroneError::ModelMissing(
                "Kokoro espeak-ng-data directory".into(),
            ));
        }
        if self.lexicons.is_empty() {
            return Err(WroneError::ModelMissing(
                "Kokoro lexicon (lexicon-us-en.txt or lexicon-zh.txt)".into(),
            ));
        }
        for lexicon in &self.lexicons {
            if !lexicon.is_file() {
                return Err(WroneError::ModelMissing(lexicon.display().to_string()));
            }
        }
        Ok(())
    }
}

/// Per-synthesis timings used by the latency gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SynthesisTimings {
    pub segments: usize,
    /// Time until the first segment's samples were ready.
    pub first_segment_ms: u128,
    pub total_ms: u128,
}

pub struct SherpaKokoroTts {
    paths: KokoroModelPaths,
    tts: OfflineTts,
    sample_rate: u32,
    speakers: i32,
}

impl SherpaKokoroTts {
    pub fn new(paths: KokoroModelPaths) -> Result<Self> {
        paths.require_files()?;

        let model_config = OfflineTtsKokoroModelConfig {
            model: Some(path_string(&paths.model)?),
            voices: Some(path_string(&paths.voices)?),
            tokens: Some(path_string(&paths.tokens)?),
            data_dir: paths.data_dir.as_deref().map(path_string).transpose()?,
            lexicon: Some(
                paths
                    .lexicons
                    .iter()
                    .map(|path| path_string(path))
                    .collect::<Result<Vec<_>>>()?
                    .join(","),
            ),
            lang: None,
            ..Default::default()
        };

        let config = OfflineTtsConfig {
            model: OfflineTtsModelConfig {
                kokoro: model_config,
                num_threads: DEFAULT_THREADS,
                debug: false,
                provider: Some("cpu".to_string()),
                ..Default::default()
            },
            // Our segmenter already splits the text; one sentence per call
            // keeps the first packet small and the timing predictable.
            max_num_sentences: 1,
            ..Default::default()
        };

        let tts = OfflineTts::create(&config).ok_or_else(|| {
            WroneError::Tts(format!(
                "sherpa-onnx could not create the Kokoro engine from {}",
                paths.model.display()
            ))
        })?;

        let sample_rate = tts.sample_rate();
        if sample_rate <= 0 {
            return Err(WroneError::Tts(
                "Kokoro reported an invalid sample rate".into(),
            ));
        }
        let speakers = tts.num_speakers();
        debug!(
            path = %paths.model.display(),
            sample_rate,
            speakers,
            threads = DEFAULT_THREADS,
            "Kokoro TTS ready"
        );

        Ok(Self {
            paths,
            tts,
            sample_rate: sample_rate as u32,
            speakers,
        })
    }

    pub fn paths(&self) -> &KokoroModelPaths {
        &self.paths
    }

    pub fn speakers(&self) -> i32 {
        self.speakers
    }

    /// Synthesize a short fixed phrase once so onnxruntime allocates its
    /// arenas and worker threads before the first user-visible request.
    ///
    /// The daemon must call this during startup (W-015); the CLI calls it
    /// after loading the model and reports the cost separately. Warmup is
    /// never included in the first-packet measurement (same policy as the
    /// LLM warmup in ADR-010).
    pub fn warmup(&self) -> Result<u128> {
        let request = TtsRequest {
            text: "你好".to_string(),
            voice: Some(DEFAULT_SPEAKER.to_string()),
            speed: 1.0,
        };
        let started = Instant::now();
        self.synthesize_with_timings(&request)?;
        Ok(started.elapsed().as_millis())
    }

    /// Synthesize and report first-segment latency. The trait implementation
    /// discards the timings; the CLI uses this for the performance evidence.
    pub fn synthesize_with_timings(
        &self,
        request: &TtsRequest,
    ) -> Result<(AudioBuffer, SynthesisTimings)> {
        let text = request.text.trim();
        if text.is_empty() {
            return Err(WroneError::Tts("cannot synthesize empty text".into()));
        }
        if !(0.5..=2.0).contains(&request.speed) {
            return Err(WroneError::Tts(format!(
                "tts.speed must be between 0.5 and 2.0 (got {})",
                request.speed
            )));
        }

        let segments = segment_text(text);
        if segments.is_empty() {
            return Err(WroneError::Tts(
                "text contains no speakable characters".into(),
            ));
        }

        let sid = resolve_speaker(request.voice.as_deref(), self.speakers)?;
        let started = Instant::now();
        let mut first_segment_ms = 0_u128;
        let mut samples = Vec::new();
        let mut output_rate = None;

        for (index, segment) in segments.iter().enumerate() {
            let segment_started = Instant::now();
            let config = GenerationConfig {
                speed: request.speed,
                sid,
                ..Default::default()
            };
            let audio = self
                .tts
                .generate_with_config(segment, &config, None::<fn(&[f32], f32) -> bool>)
                .ok_or_else(|| {
                    WroneError::Tts(format!(
                        "Kokoro failed on segment {}/{} ({} chars)",
                        index + 1,
                        segments.len(),
                        segment.chars().count()
                    ))
                })?;

            let rate = audio.sample_rate();
            if rate <= 0 {
                return Err(WroneError::Tts(
                    "Kokoro returned an invalid sample rate".into(),
                ));
            }
            match output_rate {
                Some(expected) if expected != rate => {
                    return Err(WroneError::Tts(format!(
                        "Kokoro changed sample rate mid-utterance ({expected} -> {rate})"
                    )));
                }
                Some(_) => {}
                None => output_rate = Some(rate),
            }

            let elapsed = segment_started.elapsed();
            if index == 0 {
                first_segment_ms = elapsed.as_millis();
            }
            debug!(
                segment = index + 1,
                of = segments.len(),
                chars = segment.chars().count(),
                elapsed_ms = elapsed.as_millis(),
                "Kokoro segment synthesized"
            );

            samples.extend_from_slice(audio.samples());
        }

        if samples.is_empty() {
            return Err(WroneError::Tts("Kokoro produced no audio".into()));
        }

        let audio = AudioBuffer {
            sample_rate: output_rate.expect("at least one segment produced audio") as u32,
            samples,
        };
        let timings = SynthesisTimings {
            segments: segments.len(),
            first_segment_ms,
            total_ms: started.elapsed().as_millis(),
        };
        Ok((audio, timings))
    }
}

impl TtsEngine for SherpaKokoroTts {
    fn name(&self) -> &str {
        "sherpa-kokoro"
    }

    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn synthesize(&self, request: &TtsRequest) -> Result<AudioBuffer> {
        self.synthesize_with_timings(request)
            .map(|(audio, _timings)| audio)
    }
}

fn path_string(path: &Path) -> Result<String> {
    path.to_str().map(str::to_string).ok_or_else(|| {
        WroneError::Config(format!("model path is not valid UTF-8: {}", path.display()))
    })
}

/// Resolve `tts.voice` to a Kokoro speaker id.
///
/// Numeric ids are accepted for all 103 voices. `zh`/`default`/`auto` select
/// the bundled Chinese voice; `en` selects speaker 0.
pub fn resolve_speaker(voice: Option<&str>, speakers: i32) -> Result<i32> {
    let voice = voice.map(str::trim).filter(|voice| !voice.is_empty());
    let sid = match voice {
        None | Some("default") | Some("auto") | Some("zh") | Some("zh-cn") => {
            if speakers > DEFAULT_SPEAKER {
                DEFAULT_SPEAKER
            } else {
                0
            }
        }
        Some("en") | Some("en-us") | Some("en-gb") => 0,
        Some(other) => other.parse::<i32>().map_err(|_| {
            WroneError::Config(format!(
                "unknown TTS voice {other:?}; use a numeric Kokoro speaker id (0-{}), zh, en or default",
                speakers.saturating_sub(1)
            ))
        })?,
    };

    if sid < 0 || (speakers > 0 && sid >= speakers) {
        return Err(WroneError::Config(format!(
            "Kokoro speaker id {sid} is out of range (0-{})",
            speakers.saturating_sub(1)
        )));
    }
    Ok(sid)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths_with_missing_model() -> KokoroModelPaths {
        KokoroModelPaths {
            model: PathBuf::from("/nonexistent/kokoro/model.onnx"),
            voices: PathBuf::from("/nonexistent/kokoro/voices.bin"),
            tokens: PathBuf::from("/nonexistent/kokoro/tokens.txt"),
            data_dir: None,
            lexicons: Vec::new(),
        }
    }

    #[test]
    fn missing_model_reports_model_missing() {
        let err = paths_with_missing_model().require_files().unwrap_err();
        assert!(matches!(err, WroneError::ModelMissing(_)), "{err}");
    }

    #[test]
    fn missing_model_directory_is_reported() {
        let err = KokoroModelPaths::from_model_dir(Path::new("/nonexistent/kokoro")).unwrap_err();
        let message = err.to_string();
        assert!(message.contains("model.onnx"), "{message}");
    }

    #[test]
    fn speakers_resolve_to_ids() {
        assert_eq!(resolve_speaker(None, 103).unwrap(), DEFAULT_SPEAKER);
        assert_eq!(resolve_speaker(Some("zh"), 103).unwrap(), DEFAULT_SPEAKER);
        assert_eq!(resolve_speaker(Some("18"), 103).unwrap(), 18);
        assert_eq!(resolve_speaker(Some("en"), 103).unwrap(), 0);
        assert!(resolve_speaker(Some("103"), 103).is_err());
        assert!(resolve_speaker(Some("narrator"), 103).is_err());
    }

    #[test]
    fn unknown_speaker_mentions_the_range() {
        let err = resolve_speaker(Some("narrator"), 103).unwrap_err();
        assert!(err.to_string().contains("0-102"), "{err}");
    }
}
