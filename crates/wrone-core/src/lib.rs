#![forbid(unsafe_code)]

//! Pipeline orchestration and the single-flight dictation state machine.
//!
//! This crate owns state transitions, timeouts, playback lifecycle and
//! fallback policy. Adapters never call each other directly.

pub mod config_apply;
pub mod daemon;
pub mod ibus_control;
pub mod notify;
pub mod pipeline;
pub mod runtime;
pub mod state;

pub use daemon::Daemon;
pub use pipeline::{ConfigApply, HistoryEntry, Pipeline, PipelineDeps, StreamingSession};
pub use runtime::{
    CaptureBackend, CaptureHandle, CaptureSession, DictationDriver, DictationOperations,
    MockCaptureBackend, PwRecordBackend,
};
pub use state::StateMachine;
