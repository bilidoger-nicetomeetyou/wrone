//! Energy-based speech endpointing.
//!
//! The detector works on fixed 20 ms frames and never allocates on the audio
//! callback path beyond appending to the recording buffer it owns. It is
//! deliberately simple and deterministic: no model download, no hidden state,
//! and no fallback to a cloud VAD (F-02). A model-based VAD can replace it
//! behind the same `SpeechDetector` API later.

use std::collections::VecDeque;

use wrone_foundation::Result;
use wrone_foundation::{WroneError, contracts::AudioChunk};

/// Endpointing thresholds. All durations are milliseconds.
#[derive(Debug, Clone, PartialEq)]
pub struct VadOptions {
    /// Analysis frame length.
    pub frame_ms: u32,
    /// RMS above this counts as voiced.
    pub energy_threshold: f32,
    /// Consecutive voiced audio that starts an utterance.
    pub speech_start_ms: u32,
    /// Trailing silence that ends an utterance.
    pub endpoint_silence_ms: u32,
    /// Audio kept from before the first voiced frame.
    pub pre_roll_ms: u32,
    /// Silence kept after the last voiced frame.
    pub end_padding_ms: u32,
    /// Hard cap for one utterance.
    pub max_seconds: f32,
}

impl Default for VadOptions {
    fn default() -> Self {
        Self {
            frame_ms: 20,
            energy_threshold: 0.012,
            speech_start_ms: 120,
            endpoint_silence_ms: 600,
            pre_roll_ms: 200,
            end_padding_ms: 120,
            max_seconds: 60.0,
        }
    }
}

impl VadOptions {
    pub fn validate(&self) -> Result<()> {
        if self.frame_ms == 0 {
            return Err(WroneError::Audio("VAD frame_ms must be > 0".into()));
        }
        if !(0.0..=1.0).contains(&self.energy_threshold) {
            return Err(WroneError::Audio(
                "VAD energy_threshold must be within 0.0..=1.0".into(),
            ));
        }
        if self.speech_start_ms == 0 {
            return Err(WroneError::Audio("VAD speech_start_ms must be > 0".into()));
        }
        if self.endpoint_silence_ms == 0 {
            return Err(WroneError::Audio(
                "VAD endpoint_silence_ms must be > 0".into(),
            ));
        }
        if self.max_seconds <= 0.0 || !self.max_seconds.is_finite() {
            return Err(WroneError::Audio("VAD max_seconds must be > 0".into()));
        }
        Ok(())
    }
}

/// Why the detector stopped collecting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndReason {
    Silence,
    MaxDuration,
    SourceEnded,
}

/// Result of one detected utterance.
#[derive(Debug, Clone, PartialEq)]
pub struct DetectedSpeech {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    pub reason: EndReason,
}

impl DetectedSpeech {
    pub fn duration_ms(&self) -> u64 {
        if self.sample_rate == 0 {
            0
        } else {
            self.samples.len() as u64 * 1_000 / u64::from(self.sample_rate)
        }
    }
}

/// Incremental state reported for each pushed chunk.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Detection {
    pub started: bool,
    pub ended: bool,
    /// Samples from the pushed chunk that belong to this utterance. When
    /// `ended` is set, the remaining samples belong to the next utterance
    /// (or to trailing silence) and must not be dropped.
    pub consumed: usize,
}

pub struct SpeechDetector {
    options: VadOptions,
    sample_rate: u32,
    frame_len: usize,
    /// Samples that did not fill a whole frame yet.
    residual: Vec<f32>,
    /// Recent frames kept so the utterance starts on the first phoneme.
    pre_roll: VecDeque<Vec<f32>>,
    pre_roll_frames: usize,
    in_speech: bool,
    voiced_ms: u32,
    silent_ms: u32,
    total_ms: u64,
    /// End of the last voiced frame inside `recorded`.
    last_voiced_len: usize,
    recorded: Vec<f32>,
    end_reason: Option<EndReason>,
}

impl SpeechDetector {
    pub fn new(options: VadOptions, sample_rate: u32) -> Result<Self> {
        options.validate()?;
        if sample_rate == 0 {
            return Err(WroneError::Audio("sample rate must be non-zero".into()));
        }
        let frame_len = (sample_rate as usize * options.frame_ms as usize) / 1_000;
        if frame_len == 0 {
            return Err(WroneError::Audio(
                "VAD frame is shorter than one sample".into(),
            ));
        }
        let pre_roll_frames = (options.pre_roll_ms / options.frame_ms) as usize;
        Ok(Self {
            options,
            sample_rate,
            frame_len,
            residual: Vec::new(),
            pre_roll: VecDeque::with_capacity(pre_roll_frames + 1),
            pre_roll_frames,
            in_speech: false,
            voiced_ms: 0,
            silent_ms: 0,
            total_ms: 0,
            last_voiced_len: 0,
            recorded: Vec::new(),
            end_reason: None,
        })
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn in_speech(&self) -> bool {
        self.in_speech
    }

    pub fn elapsed_ms(&self) -> u64 {
        self.total_ms
    }

    pub fn has_speech(&self) -> bool {
        self.last_voiced_len > 0
    }

    pub fn end_reason(&self) -> Option<EndReason> {
        self.end_reason
    }

    /// Feed one chunk. Chunks of any length are split into frames.
    ///
    /// When an utterance ends inside the chunk, [`Detection::consumed`] marks
    /// the split point so the caller can hand the remainder to a fresh
    /// detector instead of losing the first samples of the next sentence.
    pub fn push(&mut self, chunk: &AudioChunk) -> Detection {
        let mut detection = Detection {
            consumed: chunk.samples.len(),
            ..Detection::default()
        };
        if chunk.sample_rate != self.sample_rate {
            // A mismatch here is a programming error upstream; keep the
            // detector honest instead of silently resampling.
            tracing::warn!(
                expected = self.sample_rate,
                got = chunk.sample_rate,
                "ignoring audio with a mismatched sample rate"
            );
            detection.consumed = 0;
            return detection;
        }
        if self.end_reason.is_some() {
            detection.consumed = 0;
            return detection;
        }

        let mut frame = Vec::with_capacity(self.frame_len);
        for (index, &sample) in chunk.samples.iter().enumerate() {
            self.residual.push(sample);
            if self.residual.len() == self.frame_len {
                frame.extend_from_slice(&self.residual);
                self.residual.clear();
                let (started, ended) = self.push_frame(&frame);
                detection.started |= started;
                detection.ended |= ended;
                detection.consumed = index + 1;
                frame.clear();
                if self.end_reason.is_some() {
                    break;
                }
            }
        }
        detection
    }

    fn push_frame(&mut self, frame: &[f32]) -> (bool, bool) {
        let rms = rms(frame);
        let voiced = rms >= self.options.energy_threshold;
        self.total_ms += u64::from(self.options.frame_ms);

        if !self.in_speech {
            if voiced {
                self.voiced_ms += self.options.frame_ms;
                if self.voiced_ms >= self.options.speech_start_ms {
                    self.in_speech = true;
                    let mut started_samples = Vec::new();
                    while let Some(old) = self.pre_roll.pop_front() {
                        started_samples.extend_from_slice(&old);
                    }
                    started_samples.extend_from_slice(frame);
                    self.recorded = started_samples;
                    self.last_voiced_len = self.recorded.len();
                    self.silent_ms = 0;
                    return (true, self.check_max_duration());
                }
            } else {
                self.voiced_ms = 0;
            }
            if self.pre_roll_frames > 0 {
                self.pre_roll.push_back(frame.to_vec());
                while self.pre_roll.len() > self.pre_roll_frames {
                    self.pre_roll.pop_front();
                }
            }
            return (false, self.finished_without_speech());
        }

        self.recorded.extend_from_slice(frame);
        if voiced {
            self.silent_ms = 0;
            self.last_voiced_len = self.recorded.len();
        } else {
            self.silent_ms += self.options.frame_ms;
        }

        if self.silent_ms >= self.options.endpoint_silence_ms {
            self.end_reason = Some(EndReason::Silence);
            return (false, true);
        }
        (false, self.check_max_duration())
    }

    fn check_max_duration(&mut self) -> bool {
        let max_ms = (self.options.max_seconds * 1_000.0) as u64;
        if self.total_ms >= max_ms {
            self.end_reason = Some(EndReason::MaxDuration);
            return true;
        }
        false
    }

    fn finished_without_speech(&mut self) -> bool {
        let max_ms = (self.options.max_seconds * 1_000.0) as u64;
        if self.total_ms >= max_ms {
            self.end_reason = Some(EndReason::MaxDuration);
            return true;
        }
        false
    }

    /// Close the utterance. Returns `None` when no speech was detected.
    pub fn finish(mut self) -> Option<DetectedSpeech> {
        if self.last_voiced_len == 0 {
            return None;
        }
        let reason = self.end_reason.unwrap_or(EndReason::SourceEnded);
        let padding = (self.sample_rate as usize * self.options.end_padding_ms as usize) / 1_000;
        let keep = (self.last_voiced_len + padding).min(self.recorded.len());
        self.recorded.truncate(keep);
        Some(DetectedSpeech {
            samples: self.recorded,
            sample_rate: self.sample_rate,
            reason,
        })
    }
}

fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum: f32 = samples.iter().map(|s| s * s).sum();
    (sum / samples.len() as f32).sqrt()
}

/// Read chunks until the detector reports the end of an utterance.
///
/// Returns `WroneError::Audio` when `max_seconds` elapses without speech.
pub fn record_until_endpoint<S: ?Sized + wrone_foundation::contracts::AudioSource>(
    source: &mut S,
    options: VadOptions,
) -> Result<DetectedSpeech> {
    let mut detector = SpeechDetector::new(options.clone(), source.sample_rate())?;
    loop {
        let chunk = source.read_chunk()?;
        if chunk.is_empty() {
            break;
        }
        let detection = detector.push(&chunk);
        if detection.ended {
            break;
        }
    }
    detector.finish().ok_or_else(|| {
        WroneError::Audio(format!(
            "no speech detected within {} ms",
            (options.max_seconds * 1_000.0) as u64
        ))
    })
}

/// Collect a fixed amount of audio, used by `wrone record --seconds`.
pub fn record_duration<S: ?Sized + wrone_foundation::contracts::AudioSource>(
    source: &mut S,
    millis: u64,
) -> Result<AudioChunk> {
    if millis == 0 {
        return Err(WroneError::Audio("recording duration must be > 0".into()));
    }
    let target = (u64::from(source.sample_rate()) * millis / 1_000) as usize;
    let mut samples = Vec::with_capacity(target);
    while samples.len() < target {
        let chunk = source.read_chunk()?;
        if chunk.is_empty() {
            break;
        }
        samples.extend_from_slice(&chunk.samples);
    }
    samples.truncate(target);
    if samples.is_empty() {
        return Err(WroneError::Audio("capture produced no audio".into()));
    }
    AudioChunk::new(source.sample_rate(), samples)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(sample_rate: u32, millis: u32, amplitude: f32) -> AudioChunk {
        let n = sample_rate as usize * millis as usize / 1_000;
        let samples = (0..n)
            .map(|i| {
                let t = i as f32 / sample_rate as f32;
                amplitude * (2.0 * std::f32::consts::PI * 220.0 * t).sin()
            })
            .collect();
        AudioChunk::new(sample_rate, samples).unwrap()
    }

    fn silence(sample_rate: u32, millis: u32) -> AudioChunk {
        let n = sample_rate as usize * millis as usize / 1_000;
        AudioChunk::new(sample_rate, vec![0.0; n]).unwrap()
    }

    #[test]
    fn pure_silence_is_not_speech() {
        let mut detector = SpeechDetector::new(VadOptions::default(), 16_000).unwrap();
        for _ in 0..100 {
            let detection = detector.push(&silence(16_000, 20));
            assert!(!detection.started);
        }
        assert!(detector.finish().is_none());
    }

    #[test]
    fn tone_starts_and_endpoint_silence_stops() {
        let mut detector = SpeechDetector::new(VadOptions::default(), 16_000).unwrap();
        let mut started_at = None;
        for i in 0..50 {
            let detection = detector.push(&tone(16_000, 20, 0.2));
            if detection.started {
                started_at.get_or_insert(i);
            }
        }
        assert!(started_at.is_some_and(|frame| frame <= 7), "start was late");

        let mut ended_at = None;
        for i in 0..60 {
            let detection = detector.push(&silence(16_000, 20));
            if detection.ended {
                ended_at = Some(i);
                break;
            }
        }
        // 600 ms endpoint silence at 20 ms per frame.
        assert_eq!(ended_at, Some(29));

        let speech = detector.finish().expect("speech");
        assert_eq!(speech.reason, EndReason::Silence);
        assert!(speech.duration_ms() >= 1_000);
        assert!(speech.duration_ms() <= 1_400);
    }

    #[test]
    fn pre_roll_is_included_in_the_recording() {
        let options = VadOptions {
            pre_roll_ms: 200,
            ..VadOptions::default()
        };
        let mut detector = SpeechDetector::new(options, 16_000).unwrap();
        for _ in 0..10 {
            detector.push(&silence(16_000, 20));
        }
        for _ in 0..10 {
            detector.push(&tone(16_000, 20, 0.2));
        }
        for _ in 0..10 {
            detector.push(&silence(16_000, 20));
        }
        let speech = detector.finish().unwrap();

        // The detector triggers after 120 ms of speech, but pre-roll keeps the
        // preceding 200 ms so the onset is not clipped.
        let head = &speech.samples[..4_800.min(speech.samples.len())];
        let head_rms = (head.iter().map(|s| s * s).sum::<f32>() / head.len() as f32).sqrt();
        assert!(head_rms > 0.05, "pre-roll did not capture the onset");

        // 200 ms voiced + 200 ms pre-roll (same audio) + 120 ms padding.
        let delta = speech.duration_ms().abs_diff(420);
        assert!(delta <= 60, "duration {} ms", speech.duration_ms());
    }

    #[test]
    fn max_duration_stops_a_long_utterance() {
        let options = VadOptions {
            max_seconds: 0.5,
            ..VadOptions::default()
        };
        let mut detector = SpeechDetector::new(options, 16_000).unwrap();
        let mut ended = false;
        for _ in 0..100 {
            if detector.push(&tone(16_000, 20, 0.2)).ended {
                ended = true;
                break;
            }
        }
        assert!(ended);
        let speech = detector.finish().unwrap();
        assert_eq!(speech.reason, EndReason::MaxDuration);
        assert!(speech.duration_ms() <= 520);
    }

    #[test]
    fn chunk_tail_after_endpoint_belongs_to_the_next_detector() {
        let options = VadOptions {
            speech_start_ms: 20,
            endpoint_silence_ms: 20,
            pre_roll_ms: 0,
            end_padding_ms: 0,
            ..VadOptions::default()
        };
        let frame = 320; // 20 ms at 16 kHz
        let mut samples = vec![0.2; frame];
        samples.extend(vec![0.0; frame]);
        samples.extend(vec![0.2; frame * 3]);
        let chunk = AudioChunk::new(16_000, samples).unwrap();

        let mut detector = SpeechDetector::new(options.clone(), 16_000).unwrap();
        let detection = detector.push(&chunk);
        assert!(detection.started);
        assert!(detection.ended);
        assert_eq!(detection.consumed, frame * 2);
        assert!(detector.finish().is_some());

        let tail = AudioChunk::new(16_000, chunk.samples[detection.consumed..].to_vec()).unwrap();
        assert_eq!(tail.samples.len(), frame * 3);
        let mut next = SpeechDetector::new(options, 16_000).unwrap();
        assert!(next.push(&tail).started);
        let speech = next.finish().expect("tail must keep the next sentence");
        assert!(speech.samples.iter().any(|sample| *sample > 0.0));
    }

    #[test]
    fn no_speech_has_a_clear_error() {
        struct SilenceSource {
            remaining: usize,
        }
        impl wrone_foundation::contracts::AudioSource for SilenceSource {
            fn sample_rate(&self) -> u32 {
                16_000
            }
            fn read_chunk(&mut self) -> Result<AudioChunk> {
                if self.remaining == 0 {
                    return Ok(AudioChunk::empty(16_000));
                }
                self.remaining -= 1;
                Ok(silence(16_000, 20))
            }
        }
        let mut source = SilenceSource { remaining: 30 };
        let err = record_until_endpoint(&mut source, VadOptions::default()).unwrap_err();
        assert!(err.to_string().contains("no speech detected"));
    }
}
