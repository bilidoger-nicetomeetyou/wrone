//! End-to-end VAD behaviour with a real WAV file source.

use std::path::Path;

use wrone_audio::vad::{EndReason, VadOptions, record_duration, record_until_endpoint};
use wrone_audio::wav::{WavSource, write_wav};

fn tone(sample_rate: u32, millis: u32, amplitude: f32) -> Vec<f32> {
    let n = sample_rate as usize * millis as usize / 1_000;
    (0..n)
        .map(|i| {
            let t = i as f32 / sample_rate as f32;
            amplitude * (2.0 * std::f32::consts::PI * 220.0 * t).sin()
        })
        .collect()
}

fn silence(sample_rate: u32, millis: u32) -> Vec<f32> {
    vec![0.0; sample_rate as usize * millis as usize / 1_000]
}

fn fixture(path: &Path) {
    let mut samples = silence(16_000, 500);
    samples.extend(tone(16_000, 800, 0.25));
    samples.extend(silence(16_000, 1_500));
    write_wav(path, 16_000, &samples).unwrap();
}

#[test]
fn endpoint_detection_trims_a_wav_utterance() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("utterance.wav");
    fixture(&path);

    let mut source = WavSource::open(&path).unwrap();
    let speech = record_until_endpoint(&mut source, VadOptions::default()).unwrap();

    assert_eq!(speech.reason, EndReason::Silence);
    // 200 ms pre-roll + 800 ms tone + 120 ms padding.
    let delta = speech.duration_ms().abs_diff(1_120);
    assert!(delta <= 120, "duration {} ms", speech.duration_ms());
    let peak = speech
        .samples
        .iter()
        .fold(0.0_f32, |acc, sample| acc.max(sample.abs()));
    assert!(peak > 0.2, "speech audio was not captured");
}

#[test]
fn silent_wav_reports_no_speech() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("silence.wav");
    write_wav(&path, 16_000, &silence(16_000, 500)).unwrap();

    let mut source = WavSource::open(&path).unwrap();
    let err = record_until_endpoint(&mut source, VadOptions::default()).unwrap_err();
    assert!(err.to_string().contains("no speech detected"));
}

#[test]
fn fixed_duration_capture_is_sample_accurate() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("long.wav");
    write_wav(&path, 16_000, &silence(16_000, 2_000)).unwrap();

    let mut source = WavSource::open(&path).unwrap();
    let audio = record_duration(&mut source, 750).unwrap();
    assert_eq!(audio.sample_rate, 16_000);
    assert_eq!(audio.samples.len(), 12_000);
    assert_eq!(audio.duration_ms(), 750);
}
