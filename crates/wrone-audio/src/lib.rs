#![forbid(unsafe_code)]

//! Audio capture and playback.
//!
//! The production backend shells out to PipeWire's `pw-record` / `pw-play`
//! because this host has the runtime but no ALSA/PipeWire development headers.
//! Arguments are always passed as an array, never through a shell (F-07).

pub mod capture;
pub mod devices;
pub mod playback;
pub mod resample;
pub mod vad;
pub mod wav;

pub use capture::{CaptureControl, PwRecordSource};
pub use devices::{AudioDevice, list_audio_sources, validate_device};
pub use playback::{NullSink, PwPlaySink};
pub use vad::{
    DetectedSpeech, Detection, EndReason, SpeechDetector, VadOptions, record_duration,
    record_until_endpoint,
};
pub use wav::WavSource;
