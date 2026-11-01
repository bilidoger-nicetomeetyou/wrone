//! Real-model integration tests for the sherpa-onnx adapters.
//!
//! Opt-in: set `WRONE_ASR_TEST_DIR` to a streaming zipformer profile and
//! `WRONE_ASR_FINAL_DIR` to a SenseVoice profile. The test prints `SKIP` when
//! the fixtures are absent; the W-007/W-008 evidence script always sets both.

#![cfg(feature = "sherpa")]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use wrone_asr::model::{OfflineModelPaths, StreamingModelPaths};
use wrone_asr::{AsrEngine, SenseVoiceFinalizer, SherpaStreamingAsr, StreamingOptions};
use wrone_foundation::contracts::{AsrFinalizer, AudioChunk};

fn fixture_dir(key: &str) -> Option<PathBuf> {
    std::env::var_os(key)
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
}

fn read_wav(path: &PathBuf) -> (u32, Vec<f32>) {
    let mut reader = hound::WavReader::open(path).expect("open wav");
    let spec = reader.spec();
    assert_eq!(spec.channels, 1, "fixtures must be mono");
    let samples: Vec<f32> = reader
        .samples::<i16>()
        .map(|s| s.expect("sample") as f32 / 32_768.0)
        .collect();
    (spec.sample_rate, samples)
}

#[test]
fn streaming_zipformer_decodes_real_fixture() {
    let Some(dir) = fixture_dir("WRONE_ASR_TEST_DIR") else {
        eprintln!("SKIP streaming_zipformer_decodes_real_fixture: WRONE_ASR_TEST_DIR unset");
        return;
    };
    let paths = StreamingModelPaths::from_dir(&dir).expect("discover streaming model");
    let load_started = Instant::now();
    let engine = SherpaStreamingAsr::new(&paths, StreamingOptions::default()).expect("load model");
    let load_ms = load_started.elapsed().as_millis();

    let (sample_rate, samples) = read_wav(&dir.join("test_wavs/0.wav"));
    assert_eq!(sample_rate, 16_000);

    let mut session = engine.create_session().unwrap();
    let mut partials = 0_usize;
    let decode_started = Instant::now();
    for chunk in samples.chunks(1_600) {
        let audio = AudioChunk::new(sample_rate, chunk.to_vec()).unwrap();
        if let Some(partial) = session.accept(&audio).unwrap() {
            partials += 1;
            assert!(!partial.is_final);
        }
    }
    let final_transcript = session.finish().unwrap();
    let decode_elapsed = decode_started.elapsed();
    assert!(final_transcript.is_final);
    assert!(
        partials > 0,
        "streaming decode produced no partial hypotheses"
    );

    let lower = final_transcript.text.to_lowercase();
    assert!(
        lower.contains("monday"),
        "expected the fixture utterance, got {:?}",
        final_transcript.text
    );
    assert!(final_transcript.text.contains("星期三"));
    let audio_secs = samples.len() as f64 / 16_000.0;
    eprintln!(
        "streaming: text={:?} partials={partials} load_ms={load_ms} decode_ms={} rtf={:.3}",
        final_transcript.text,
        decode_elapsed.as_millis(),
        decode_elapsed.as_secs_f64() / audio_secs
    );
}

#[test]
fn sensevoice_second_pass_refines_real_fixture() {
    let Some(dir) = fixture_dir("WRONE_ASR_FINAL_DIR") else {
        eprintln!("SKIP sensevoice_second_pass_refines_real_fixture: WRONE_ASR_FINAL_DIR unset");
        return;
    };
    let Some(streaming_dir) = fixture_dir("WRONE_ASR_TEST_DIR") else {
        eprintln!("SKIP sensevoice_second_pass_refines_real_fixture: WRONE_ASR_TEST_DIR unset");
        return;
    };
    let paths = OfflineModelPaths::from_dir(&dir).expect("discover offline model");
    let finalizer = SenseVoiceFinalizer::new(&paths, 2).expect("load sensevoice");

    let (sample_rate, samples) = read_wav(&streaming_dir.join("test_wavs/0.wav"));
    let audio = AudioChunk::new(sample_rate, samples).unwrap();
    let started = Instant::now();
    let outcome = finalizer
        .finalize(&audio, Duration::from_millis(1_500))
        .expect("second pass");
    let elapsed = started.elapsed();

    assert!(outcome.used_second_pass);
    assert!(
        outcome.transcript.text.to_lowercase().contains("monday"),
        "unexpected second-pass text: {:?}",
        outcome.transcript.text
    );
    assert!(
        outcome.transcript.text.contains('，'),
        "ITN punctuation missing"
    );
    assert!(elapsed < Duration::from_secs(5));
    eprintln!(
        "sensevoice: text={:?} elapsed_ms={}",
        outcome.transcript.text,
        elapsed.as_millis()
    );
}
