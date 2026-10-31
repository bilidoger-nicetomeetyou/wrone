#![forbid(unsafe_code)]

//! Pipeline orchestration and the single-flight dictation state machine.
//!
//! This crate owns state transitions, timeouts, playback lifecycle and
//! fallback policy. Adapters never call each other directly.

pub mod daemon;
pub mod ibus_control;
pub mod pipeline;
pub mod portal;
pub mod state;

pub use daemon::Daemon;
pub use pipeline::{HistoryEntry, Pipeline, PipelineDeps};
pub use state::StateMachine;
