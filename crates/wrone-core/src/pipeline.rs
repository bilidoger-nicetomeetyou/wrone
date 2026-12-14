use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use parking_lot::{Mutex, RwLock};
use tokio::sync::broadcast;
use wrone_asr::{AsrEngine, AsrSession};
use wrone_foundation::config::WroneConfig;
use wrone_foundation::contracts::{
    AsrFinalizer, AudioChunk, AudioSink, AudioSource, CoreEvent, DictationOutcome,
    FinalPassOutcome, Language, PipelineState, PlaybackHandle, PlaybackState, RewriteRequest,
    RewriteResult, Transcript, TtsRequest,
};
use wrone_foundation::{Result, WroneError};
use wrone_llm::TextRewriter;
use wrone_llm::validate::sanitize_output;
use wrone_tts::TtsEngine;

use crate::config_apply::{classify_changes, merge_hot_fields};
use crate::state::StateMachine;

/// Hard cap for the in-memory audio retained for a second pass. The audio is
/// never written to disk (F-03); the cap only bounds memory use if a source
/// produces more than one maximal dictation.
const MAX_SECOND_PASS_SECONDS: usize = 300;

/// One committed transcript retained for `Speak(last)` and the tray menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryEntry {
    pub text: String,
    pub used_llm: bool,
}

/// A streaming dictation session owned by the audio worker thread.
///
/// The pipeline keeps state-machine ownership while the caller owns the
/// blocking audio loop. The session is not `Sync` by design: it must never be
/// touched from two threads at once (F-04).
pub struct StreamingSession {
    asr: Box<dyn AsrSession>,
    samples: Vec<f32>,
    sample_rate: u32,
}

impl StreamingSession {
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn recorded_samples(&self) -> usize {
        self.samples.len()
    }

    pub fn recorded_ms(&self) -> u64 {
        self.samples.len() as u64 * 1_000 / u64::from(self.sample_rate.max(1))
    }
}

/// Slack added on top of the configured second-pass budget so that a finalizer
/// which is a few milliseconds late is not treated as a timeout.
const FINALIZER_SLACK: Duration = Duration::from_millis(50);

/// Explicit dependency bundle. Keeping this as a struct makes the pipeline
/// testable with mocks and prevents hidden construction inside the core.
pub struct PipelineDeps {
    pub asr: Arc<dyn AsrEngine>,
    pub rewriter: Arc<dyn TextRewriter>,
    pub tts: Arc<dyn TtsEngine>,
    pub sink: Arc<dyn AudioSink>,
    /// Optional high-quality second-pass decoder. When absent, the streaming
    /// final is used unchanged and the reason is recorded (F-12).
    pub finalizer: Option<Arc<dyn AsrFinalizer>>,
    /// Builds a replacement TTS strategy when `tts.quality` is hot-applied
    /// (ADR-015). Real daemons provide a factory backed by `QualityTts`;
    /// headless tests use mocks.
    pub tts_factory: Option<TtsFactory>,
}

/// A rebuilt TTS engine plus any user-visible policy notice (for example an
/// `auto` downgrade, F-13).
pub struct TtsBuild {
    pub engine: Arc<dyn TtsEngine>,
    pub notices: Vec<String>,
}

pub type TtsFactory = Arc<dyn Fn(&WroneConfig) -> Result<TtsBuild> + Send + Sync>;

/// Outcome of one transactional configuration update (ADR-015).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConfigApply {
    pub applied: Vec<String>,
    pub restart_required: Vec<String>,
    pub notices: Vec<String>,
}

pub struct Pipeline {
    /// Effective configuration. Restart-required fields keep their old value
    /// until the process restarts, so `GetConfig` never reports a value the
    /// running engines do not use.
    config: RwLock<WroneConfig>,
    asr: Arc<dyn AsrEngine>,
    rewriter: Arc<dyn TextRewriter>,
    tts: RwLock<Arc<dyn TtsEngine>>,
    sink: Arc<dyn AudioSink>,
    finalizer: Option<Arc<dyn AsrFinalizer>>,
    tts_factory: Option<TtsFactory>,
    /// Serializes config updates with dictation/playback starts (ADR-015).
    config_update: Mutex<()>,
    state: StateMachine,
    playback: Arc<Mutex<Option<Box<dyn PlaybackHandle>>>>,
    /// Single-flight guard for dictation sessions. The state machine alone is
    /// not enough because two callers can observe `Idle` concurrently.
    active: AtomicBool,
    /// Monotonic speech generation. A synthesis captures the generation it
    /// entered with and may only start playback if the generation is still
    /// current; `stop_speaking` and every new speech advance it so a cancelled
    /// synthesis cannot play over a newer one.
    speech_generation: AtomicU64,
    /// Most recent committed transcripts, newest first.
    history: Mutex<VecDeque<HistoryEntry>>,
    /// Effective in-memory history limit; zero disables retention.
    history_limit: AtomicUsize,
    /// Last committed text, kept for the explicit tray "Read latest
    /// transcript" action even when history retention is disabled. It lives
    /// only in this process, is never logged and is dropped on restart.
    last_transcript: Mutex<Option<String>>,
}

fn configured_history_limit(config: &WroneConfig) -> usize {
    config.privacy.history_limit.clamp(1, 1_000)
}

fn effective_history_limit(config: &WroneConfig) -> usize {
    if config.privacy.retain_history {
        configured_history_limit(config)
    } else {
        0
    }
}

/// Map a TTS factory failure to one of the rejection codes promised by
/// ADR-015. A missing model or an I/O error while loading a strategy is a TTS
/// failure from the caller's perspective; leaking `model_missing` or `io`
/// would break the documented `config`/`busy`/`tts`/`unsupported` contract.
fn map_tts_build_error(err: WroneError) -> WroneError {
    match err {
        WroneError::Config(_)
        | WroneError::Busy(_)
        | WroneError::Tts(_)
        | WroneError::Unsupported(_) => err,
        other => WroneError::Tts(format!("cannot rebuild the TTS strategy: {other}")),
    }
}

impl Pipeline {
    pub fn new(config: WroneConfig, deps: PipelineDeps) -> Self {
        let history_limit = effective_history_limit(&config);
        let PipelineDeps {
            asr,
            rewriter,
            tts,
            sink,
            finalizer,
            tts_factory,
        } = deps;
        Self {
            config: RwLock::new(config),
            asr,
            rewriter,
            tts: RwLock::new(tts),
            sink,
            finalizer,
            tts_factory,
            config_update: Mutex::new(()),
            state: StateMachine::new(),
            playback: Arc::new(Mutex::new(None)),
            active: AtomicBool::new(false),
            speech_generation: AtomicU64::new(0),
            history: Mutex::new(VecDeque::with_capacity(history_limit)),
            history_limit: AtomicUsize::new(history_limit),
            last_transcript: Mutex::new(None),
        }
    }

    /// Snapshot of the effective configuration.
    pub fn config(&self) -> WroneConfig {
        self.config.read().clone()
    }

    /// Apply a complete desired configuration transactionally.
    ///
    /// `persist` runs after validation, the busy check and any TTS rebuild,
    /// but before the in-memory commit. A persistence failure leaves the
    /// effective configuration untouched (ADR-015).
    pub fn apply_config<F>(&self, desired: WroneConfig, persist: F) -> Result<ConfigApply>
    where
        F: FnOnce(&WroneConfig) -> Result<()>,
    {
        desired.validate()?;
        let _guard = self
            .config_update
            .try_lock()
            .ok_or_else(|| WroneError::Busy("a configuration update is in progress".into()))?;
        match self.state.current() {
            PipelineState::Idle | PipelineState::Error => {}
            current => {
                return Err(WroneError::Busy(format!(
                    "cannot update configuration while the pipeline is {current:?}"
                )));
            }
        }

        let current = self.config.read().clone();
        let changes = classify_changes(&current, &desired)?;
        let mut notices = Vec::new();
        let replacement = if changes.applied_contains("tts.quality") && current.tts.enabled {
            let factory = self.tts_factory.as_ref().ok_or_else(|| {
                WroneError::Unsupported(
                    "tts.quality cannot be hot-applied without a TTS factory".into(),
                )
            })?;
            let build = factory(&desired).map_err(map_tts_build_error)?;
            notices.extend(build.notices);
            Some(build.engine)
        } else {
            None
        };

        // Persist the full desired document first. Any failure aborts before
        // the in-memory commit, so the old configuration keeps serving.
        persist(&desired)?;

        let mut effective = current.clone();
        merge_hot_fields(&mut effective, &desired);
        if current.privacy.retain_history && !desired.privacy.retain_history {
            self.history_limit.store(0, Ordering::Release);
            self.history.lock().clear();
        } else if !current.privacy.retain_history && desired.privacy.retain_history {
            // `history_limit` itself is restart-required. Re-enabling
            // retention therefore uses the limit that is still effective in
            // this process, not the submitted one; the submitted value takes
            // effect on the next start.
            self.history_limit
                .store(configured_history_limit(&current), Ordering::Release);
        }
        *self.config.write() = effective;
        if let Some(engine) = replacement {
            *self.tts.write() = engine;
        }

        Ok(ConfigApply {
            applied: changes.applied,
            restart_required: changes.restart_required,
            notices,
        })
    }

    #[cfg(test)]
    fn tts_name(&self) -> String {
        self.tts.read().name().to_string()
    }

    pub fn state(&self) -> PipelineState {
        self.state.current()
    }

    pub fn subscribe(&self) -> broadcast::Receiver<CoreEvent> {
        self.state.subscribe()
    }

    /// Committed transcripts, newest first. The list is bounded and exists
    /// only in memory.
    pub fn history(&self) -> Vec<HistoryEntry> {
        self.history.lock().iter().cloned().collect()
    }

    /// Text of the most recently committed transcript, if any.
    ///
    /// This is independent of `privacy.retain_history`: the explicit tray
    /// action may read one utterance from memory, but no history list is kept
    /// and nothing is logged or persisted (F-03, W-037).
    pub fn latest_transcript(&self) -> Option<String> {
        self.last_transcript.lock().clone()
    }

    /// Publish a user-visible error without changing the pipeline state.
    pub fn report_error(&self, message: impl Into<String>) {
        self.state.emit(CoreEvent::Error {
            message: message.into(),
        });
    }

    /// Abort an in-flight dictation after an adapter failure.
    ///
    /// The audio worker calls this when capture or streaming ASR fails so the
    /// daemon never remains stuck in `Listening`. Failures outside a dictation
    /// only surface an error event; they never disturb playback state.
    pub fn fail_dictation(&self, err: WroneError) {
        match self.state.current() {
            PipelineState::Listening
            | PipelineState::Finalizing
            | PipelineState::Rewriting
            | PipelineState::Committing => {
                let _ = self.abort_dictation(err);
            }
            _ => {
                self.report_error(err.to_string());
                self.active.store(false, Ordering::Release);
            }
        }
    }

    fn record_history(&self, text: &str, used_llm: bool) {
        *self.last_transcript.lock() = Some(text.to_string());
        let limit = self.history_limit.load(Ordering::Acquire);
        if limit == 0 {
            return;
        }
        let mut history = self.history.lock();
        history.push_front(HistoryEntry {
            text: text.to_string(),
            used_llm,
        });
        history.truncate(limit);
    }

    /// Enter the listening state. Returns [`WroneError::Busy`] if another
    /// dictation owns the pipeline. Speaking is stopped first (TTS and
    /// dictation are mutually exclusive).
    pub fn begin_dictation(&self) -> Result<()> {
        // Block a config update for the short transition window; if one is
        // already running, do not start dictation under a half-applied config.
        let _config_guard = self
            .config_update
            .try_lock()
            .ok_or_else(|| WroneError::Busy("a configuration update is in progress".into()))?;
        match self.state.current() {
            PipelineState::Idle => {}
            PipelineState::Speaking => self.stop_speaking()?,
            PipelineState::Error => self.state.transition(PipelineState::Idle)?,
            current => {
                return Err(WroneError::Busy(format!(
                    "dictation is already active ({current:?})"
                )));
            }
        }

        if self
            .active
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(WroneError::Busy(
                "another dictation session is still active".into(),
            ));
        }

        if let Err(err) = self.state.transition(PipelineState::Listening) {
            self.active.store(false, Ordering::Release);
            return Err(err);
        }
        Ok(())
    }

    /// Stop listening and enter the finalizing stage.
    pub fn finish_listening(&self) -> Result<()> {
        if self.state.current() != PipelineState::Listening {
            return Err(WroneError::Busy(format!(
                "cannot stop dictation while {:?}",
                self.state.current()
            )));
        }
        self.state.transition(PipelineState::Finalizing)
    }

    /// Cancel any stage and return to Idle. No final text is committed after
    /// this call, even if a rewrite was already in flight.
    pub fn cancel(&self) -> Result<()> {
        self.stop_speaking()?;
        if self.state.current() != PipelineState::Idle {
            self.state.transition(PipelineState::Idle)?;
        }
        self.active.store(false, Ordering::Release);
        Ok(())
    }

    /// Read a complete source, feed it to the streaming ASR and optionally run
    /// the high-quality second pass. The returned transcript is not yet
    /// rewritten; call [`Pipeline::process_transcript`] next.
    pub fn transcribe_source(&self, source: &mut dyn AudioSource) -> Result<DictationOutcome> {
        let mut session = self.begin_stream(source.sample_rate())?;
        loop {
            match source.read_chunk() {
                Ok(chunk) if chunk.is_empty() => break,
                Ok(chunk) => {
                    if let Err(err) = self.accept_stream(&mut session, &chunk) {
                        return Err(self.abort_dictation(err));
                    }
                }
                Err(err) => return Err(self.abort_dictation(err)),
            }
        }
        self.finish_stream(session)
    }

    /// Enter the listening state and create a streaming ASR session.
    ///
    /// The daemon feeds audio from a dedicated thread through
    /// [`Pipeline::accept_stream`]; keeping the session separate from the
    /// source lets `StopDictation` end capture without a second ASR stack.
    pub fn begin_stream(&self, sample_rate: u32) -> Result<StreamingSession> {
        if sample_rate == 0 {
            return Err(WroneError::Audio(
                "audio source reported a zero sample rate".into(),
            ));
        }
        self.begin_dictation()?;
        self.begin_stream_in_session(sample_rate)
    }

    /// Create the next streaming session inside an already-active continuous
    /// dictation. The pipeline stays `Listening` between sentences, so this
    /// must not take the single-flight slot again.
    pub fn begin_stream_in_session(&self, sample_rate: u32) -> Result<StreamingSession> {
        if sample_rate == 0 {
            return Err(WroneError::Audio(
                "audio source reported a zero sample rate".into(),
            ));
        }
        match self.state.current() {
            PipelineState::Listening => {}
            current => {
                return Err(WroneError::Busy(format!(
                    "cannot start a continuous sentence while {current:?}"
                )));
            }
        }
        match self.asr.create_session() {
            Ok(asr) => Ok(StreamingSession {
                asr,
                samples: Vec::new(),
                sample_rate,
            }),
            Err(err) => Err(self.abort_dictation(err)),
        }
    }

    /// Feed one chunk and emit a partial when the streaming model changes.
    pub fn accept_stream(
        &self,
        session: &mut StreamingSession,
        chunk: &AudioChunk,
    ) -> Result<Option<String>> {
        if chunk.is_empty() {
            return Ok(None);
        }
        match self.state.current() {
            PipelineState::Listening => {}
            // `StopDictation` transitions to `Finalizing` before the capture
            // child dies; a trailing chunk is no longer part of the utterance.
            PipelineState::Finalizing => return Ok(None),
            _ => {
                return Err(WroneError::Cancelled(
                    "dictation ended before the audio chunk arrived".into(),
                ));
            }
        }
        if chunk.sample_rate != session.sample_rate {
            return Err(WroneError::Audio(format!(
                "sample rate changed mid-stream: {} -> {}",
                session.sample_rate, chunk.sample_rate
            )));
        }
        if session.samples.len() + chunk.samples.len()
            > usize::try_from(session.sample_rate).unwrap_or(64_000) * MAX_SECOND_PASS_SECONDS
        {
            return Err(WroneError::Audio(format!(
                "dictation exceeds the {MAX_SECOND_PASS_SECONDS}s second-pass limit"
            )));
        }
        session.samples.extend_from_slice(&chunk.samples);

        if let Some(partial) = session.asr.accept(chunk)?
            && !partial.is_final
        {
            self.state.emit(CoreEvent::PartialText {
                text: partial.text.clone(),
            });
            return Ok(Some(partial.text));
        }
        Ok(None)
    }

    /// Finish the streaming pass, enter `Finalizing` and run the optional
    /// high-quality second pass within the configured budget.
    pub fn finish_stream(&self, mut session: StreamingSession) -> Result<DictationOutcome> {
        // `StopDictation` moves the pipeline to `Finalizing` before the audio
        // thread has drained the last chunk. Both entry points are valid; a
        // cancelled session is not.
        match self.state.current() {
            PipelineState::Listening => self.finish_listening()?,
            PipelineState::Finalizing => {}
            _ => {
                self.active.store(false, Ordering::Release);
                return Err(WroneError::Cancelled(
                    "dictation was cancelled before finalization".into(),
                ));
            }
        }
        let streaming = match session.asr.finish() {
            Ok(transcript) => transcript,
            Err(err) => return Err(self.abort_dictation(err)),
        };

        let outcome = self.finalize_transcript(streaming, &session.samples, session.sample_rate);
        if self.state.current() != PipelineState::Finalizing {
            self.active.store(false, Ordering::Release);
            return Err(WroneError::Cancelled(
                "dictation was cancelled during the second pass".into(),
            ));
        }
        Ok(outcome)
    }

    /// Finish one sentence of a continuous session without releasing the
    /// single-flight slot. The daemon calls this at every VAD endpoint; the
    /// pipeline enters `Finalizing` for the second pass and stays armed until
    /// [`Pipeline::end_continuous`].
    pub fn finish_stream_continuous(
        &self,
        mut session: StreamingSession,
    ) -> Result<DictationOutcome> {
        match self.state.current() {
            PipelineState::Listening => self.finish_listening()?,
            PipelineState::Finalizing => {}
            _ => {
                return Err(WroneError::Cancelled(
                    "continuous dictation was cancelled before the sentence ended".into(),
                ));
            }
        }
        let streaming = match session.asr.finish() {
            Ok(transcript) => transcript,
            Err(err) => return Err(self.abort_dictation(err)),
        };
        let outcome = self.finalize_transcript(streaming, &session.samples, session.sample_rate);
        if self.state.current() != PipelineState::Finalizing {
            return Err(WroneError::Cancelled(
                "continuous dictation was cancelled during the second pass".into(),
            ));
        }
        Ok(outcome)
    }

    /// Release a continuous session after the last sentence was committed.
    ///
    /// Accepts `Listening` (nothing was said) and `Finalizing` (the stop
    /// transitioned the pipeline while the worker was still flushing).
    pub fn end_continuous(&self) -> Result<()> {
        match self.state.current() {
            PipelineState::Idle => {
                self.active.store(false, Ordering::Release);
                Ok(())
            }
            PipelineState::Listening | PipelineState::Finalizing => {
                self.active.store(false, Ordering::Release);
                self.state.transition(PipelineState::Idle)
            }
            current => Err(WroneError::Busy(format!(
                "cannot end continuous dictation while {current:?}"
            ))),
        }
    }

    /// Run the optional high-quality pass on a dedicated worker thread with a
    /// hard budget. Any failure, timeout or empty result falls back to the
    /// streaming final and records a reason (F-12).
    fn finalize_transcript(
        &self,
        streaming: Transcript,
        samples: &[f32],
        sample_rate: u32,
    ) -> DictationOutcome {
        self.finalize_transcript_with_budget(
            streaming,
            samples,
            sample_rate,
            self.config.read().asr.quality.final_pass_budget_ms(),
        )
    }

    fn finalize_transcript_with_budget(
        &self,
        streaming: Transcript,
        samples: &[f32],
        sample_rate: u32,
        budget_ms: u64,
    ) -> DictationOutcome {
        if budget_ms == 0 {
            return DictationOutcome {
                transcript: streaming,
                used_second_pass: false,
                reason: Some("quality tier disables the second pass".into()),
            };
        }

        let Some(finalizer) = self.finalizer.clone() else {
            return DictationOutcome {
                transcript: streaming,
                used_second_pass: false,
                reason: Some("no second-pass finalizer configured".into()),
            };
        };

        if samples.is_empty() {
            return DictationOutcome {
                transcript: streaming,
                used_second_pass: false,
                reason: Some("no audio captured for the second pass".into()),
            };
        }

        let audio = match AudioChunk::new(sample_rate, samples.to_vec()) {
            Ok(audio) => audio,
            Err(err) => {
                return DictationOutcome {
                    transcript: streaming,
                    used_second_pass: false,
                    reason: Some(format!("invalid second-pass audio: {err}")),
                };
            }
        };
        let budget = Duration::from_millis(budget_ms);

        // A dedicated thread keeps ASR inference off the caller (F-04). On a
        // timeout the thread is detached; the receiver simply stopped waiting,
        // so the pipeline itself is never blocked past the budget.
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let worker_audio = audio.clone();
        let worker = std::thread::Builder::new()
            .name("wrone-asr-final".into())
            .spawn(move || {
                let _ = tx.send(finalizer.finalize(&worker_audio, budget));
            });
        if let Err(err) = worker {
            return DictationOutcome {
                transcript: streaming,
                used_second_pass: false,
                reason: Some(format!("cannot start second-pass worker: {err}")),
            };
        }

        match rx.recv_timeout(budget + FINALIZER_SLACK) {
            Ok(Ok(FinalPassOutcome {
                mut transcript,
                used_second_pass,
                reason,
            })) => {
                if used_second_pass && !transcript.text.trim().is_empty() {
                    if transcript.language == Language::Auto {
                        transcript.language = streaming.language;
                    }
                    tracing::debug!(
                        budget_ms,
                        "high-quality second pass replaced the streaming final"
                    );
                    DictationOutcome {
                        transcript,
                        used_second_pass: true,
                        reason,
                    }
                } else {
                    let reason = reason
                        .unwrap_or_else(|| "second pass returned no usable transcript".to_string());
                    tracing::warn!(%reason, "second pass rejected; using streaming final");
                    DictationOutcome {
                        transcript: streaming,
                        used_second_pass: false,
                        reason: Some(reason),
                    }
                }
            }
            Ok(Err(err)) => {
                let reason = format!("second pass failed: {err}");
                tracing::warn!(%reason, "using streaming final");
                DictationOutcome {
                    transcript: streaming,
                    used_second_pass: false,
                    reason: Some(reason),
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                let reason = format!("second pass timed out after {budget_ms} ms");
                tracing::warn!(%reason, "using streaming final");
                DictationOutcome {
                    transcript: streaming,
                    used_second_pass: false,
                    reason: Some(reason),
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => DictationOutcome {
                transcript: streaming,
                used_second_pass: false,
                reason: Some("second-pass worker exited without a result".into()),
            },
        }
    }

    fn abort_dictation(&self, err: WroneError) -> WroneError {
        self.state.emit(CoreEvent::Error {
            message: err.to_string(),
        });
        let _ = self.state.transition(PipelineState::Error);
        let _ = self.state.transition(PipelineState::Idle);
        self.active.store(false, Ordering::Release);
        err
    }

    /// Run the final transcript through the LLM with a hard timeout and a
    /// validated passthrough fallback. This method owns the
    /// Finalizing→Rewriting→Committing→Idle transitions.
    pub async fn process_transcript(&self, transcript: Transcript) -> Result<RewriteResult> {
        self.process_transcript_with(transcript, false).await
    }

    /// Commit a single-shot transcript without the LLM or history. Used for
    /// password/PIN/private fields, where the text must never be shown as a
    /// partial preedit, sent to the model, or retained.
    pub async fn process_transcript_raw(&self, transcript: Transcript) -> Result<RewriteResult> {
        self.process_transcript_with(transcript, true).await
    }

    async fn process_transcript_with(
        &self,
        transcript: Transcript,
        raw: bool,
    ) -> Result<RewriteResult> {
        match self.state.current() {
            PipelineState::Finalizing => {}
            PipelineState::Listening => self.state.transition(PipelineState::Finalizing)?,
            PipelineState::Idle => {
                // Convenience for direct callers (CLI selftest, tests). This
                // still goes through the single-flight guard.
                self.begin_dictation()?;
                if let Err(err) = self.state.transition(PipelineState::Finalizing) {
                    self.active.store(false, Ordering::Release);
                    return Err(err);
                }
            }
            current => {
                return Err(WroneError::Busy(format!(
                    "cannot process a transcript while {current:?}"
                )));
            }
        }

        let text = transcript.text.trim().to_string();
        if text.is_empty() {
            if let Err(err) = self.state.transition(PipelineState::Idle) {
                self.active.store(false, Ordering::Release);
                return Err(err);
            }
            self.active.store(false, Ordering::Release);
            return Ok(RewriteResult::passthrough("", "empty transcript"));
        }

        if let Err(err) = self.state.transition(PipelineState::Rewriting) {
            self.active.store(false, Ordering::Release);
            return Err(err);
        }

        let result = if raw {
            Ok(RewriteResult::passthrough(text.clone(), "raw single-shot"))
        } else {
            self.rewrite_or_passthrough(&text, transcript.language)
                .await
        };

        if self.state.current() == PipelineState::Idle {
            self.active.store(false, Ordering::Release);
            return Err(WroneError::Cancelled(
                "dictation was cancelled before commit".into(),
            ));
        }
        if self.state.current() != PipelineState::Rewriting {
            let err = WroneError::Cancelled(format!(
                "pipeline left the rewriting stage unexpectedly ({:?})",
                self.state.current()
            ));
            self.active.store(false, Ordering::Release);
            return Err(err);
        }

        if let Err(err) = self.state.transition(PipelineState::Committing) {
            self.active.store(false, Ordering::Release);
            return Err(err);
        }

        match result {
            Ok(result) => {
                if !raw {
                    self.record_history(&result.text, result.used_llm);
                }
                // Timing anchor for the W-023 focus-switch matrix. Never log
                // the transcript: only a character count and the LLM flag.
                tracing::info!(
                    event = "final_text_ready",
                    chars = result.text.chars().count(),
                    used_llm = result.used_llm,
                    raw,
                    "final text is ready for commit"
                );
                self.state.emit(CoreEvent::FinalText {
                    text: result.text.clone(),
                    used_llm: result.used_llm,
                });
                // W-038: the engine re-arms dictation as soon as it sees the
                // Idle state event, which `transition` broadcasts. Clear the
                // single-flight flag before that broadcast so the re-arm is
                // not rejected as "another dictation session is still
                // active". No session can be running while the state is
                // Committing, so this cannot admit a second concurrent
                // session.
                self.active.store(false, Ordering::Release);
                self.state.transition(PipelineState::Idle)?;
                Ok(result)
            }
            Err(err) => {
                let err = self.abort_dictation(err);
                Err(err)
            }
        }
    }

    /// Rewrite and commit one sentence of a continuous session, then return
    /// to `Listening` instead of `Idle`. The single-flight slot stays held so
    /// the microphone and the session survive the commit.
    pub async fn process_transcript_continuous(
        &self,
        transcript: Transcript,
    ) -> Result<Option<RewriteResult>> {
        if self.state.current() != PipelineState::Finalizing {
            return Err(WroneError::Busy(format!(
                "cannot commit a continuous sentence while {:?}",
                self.state.current()
            )));
        }

        let text = transcript.text.trim().to_string();
        if text.is_empty() {
            // An empty sentence must still clear any partial preedit left in
            // the focused application. The engine treats an empty FinalText
            // as "hide preedit, commit nothing" and keeps the session armed.
            self.state.emit(CoreEvent::FinalText {
                text: String::new(),
                used_llm: false,
            });
            self.state.transition(PipelineState::Listening)?;
            return Ok(None);
        }

        if let Err(err) = self.state.transition(PipelineState::Rewriting) {
            self.active.store(false, Ordering::Release);
            return Err(err);
        }
        let result = self
            .rewrite_or_passthrough(&text, transcript.language)
            .await;

        if self.state.current() == PipelineState::Idle {
            self.active.store(false, Ordering::Release);
            return Err(WroneError::Cancelled(
                "continuous dictation was cancelled before commit".into(),
            ));
        }
        if self.state.current() != PipelineState::Rewriting {
            let err = WroneError::Cancelled(format!(
                "continuous pipeline left the rewriting stage unexpectedly ({:?})",
                self.state.current()
            ));
            self.active.store(false, Ordering::Release);
            return Err(err);
        }
        if let Err(err) = self.state.transition(PipelineState::Committing) {
            self.active.store(false, Ordering::Release);
            return Err(err);
        }

        match result {
            Ok(result) => {
                self.record_history(&result.text, result.used_llm);
                tracing::info!(
                    event = "final_text_ready",
                    chars = result.text.chars().count(),
                    used_llm = result.used_llm,
                    continuous = true,
                    "continuous sentence is ready for commit"
                );
                self.state.emit(CoreEvent::FinalText {
                    text: result.text.clone(),
                    used_llm: result.used_llm,
                });
                // Keep `active` set: the same microphone session owns the next
                // sentence. Only `end_continuous` releases the slot.
                self.state.transition(PipelineState::Listening)?;
                Ok(Some(result))
            }
            Err(err) => {
                let err = self.abort_dictation(err);
                Err(err)
            }
        }
    }

    pub async fn rewrite_or_passthrough(
        &self,
        text: &str,
        language: Language,
    ) -> Result<RewriteResult> {
        // Copy the values before awaiting: parking_lot guards must never be
        // held across an await point.
        let (enabled, timeout_ms) = {
            let config = self.config.read();
            (config.llm.enabled, config.llm.timeout_ms)
        };
        if !enabled {
            return Ok(RewriteResult::passthrough(text, "llm disabled"));
        }

        let request = RewriteRequest {
            text: text.to_string(),
            language,
        };
        let timeout = Duration::from_millis(timeout_ms);
        match tokio::time::timeout(timeout, self.rewriter.rewrite(request)).await {
            Ok(Ok(result)) => match sanitize_output(text, &result.text, language) {
                Some(cleaned) => Ok(RewriteResult {
                    text: cleaned,
                    used_llm: true,
                    reason: None,
                }),
                None => Ok(RewriteResult::passthrough(
                    text,
                    "llm output rejected by validator",
                )),
            },
            Ok(Err(err)) => {
                tracing::warn!(error = %err, "LLM rewrite failed; using raw transcript");
                Ok(RewriteResult::passthrough(text, "llm error"))
            }
            Err(_) => {
                tracing::warn!("LLM rewrite timed out; using raw transcript");
                Ok(RewriteResult::passthrough(text, "llm timeout"))
            }
        }
    }

    pub fn speak_text(&self, text: &str) -> Result<()> {
        let text = text.trim();
        // Serialize only the transition with config updates. Synthesis and
        // playback must not hold `config_update`: a long first synthesis would
        // otherwise block dictation from stopping speech normally (R3).
        let (voice, speed, generation) = {
            let _config_guard = self
                .config_update
                .try_lock()
                .ok_or_else(|| WroneError::Busy("a configuration update is in progress".into()))?;
            let (tts_enabled, voice, speed) = {
                let config = self.config.read();
                (
                    config.tts.enabled,
                    config.tts.voice.clone(),
                    config.tts.speed,
                )
            };
            if !tts_enabled {
                return Err(WroneError::Tts(
                    "TTS is disabled in the configuration".into(),
                ));
            }
            if text.is_empty() {
                return Err(WroneError::Tts("cannot speak empty text".into()));
            }

            match self.state.current() {
                PipelineState::Idle => self.state.transition(PipelineState::Speaking)?,
                PipelineState::Speaking => {
                    self.stop_speaking()?;
                    self.state.transition(PipelineState::Speaking)?;
                }
                PipelineState::Error => {
                    self.state.transition(PipelineState::Idle)?;
                    self.state.transition(PipelineState::Speaking)?;
                }
                current => {
                    return Err(WroneError::Busy(format!(
                        "cannot speak while dictation is {current:?}"
                    )));
                }
            }
            (voice, speed, self.next_speech_generation())
        };

        self.state.emit(CoreEvent::PlaybackStateChanged {
            state: PlaybackState::Synthesizing,
        });

        let request = TtsRequest {
            text: text.to_string(),
            voice,
            speed,
        };
        let engine = self.tts.read().clone();
        let audio = match engine.synthesize(&request) {
            Ok(audio) => audio,
            Err(err) => {
                self.abort_speech_state(generation);
                return Err(err);
            }
        };

        // Re-check the generation and state while holding the playback lock.
        // A concurrent stop or a newer speech advances the generation, so a
        // synthesis that outlived its own speech must not install a handle
        // (and must not stop a newer utterance's playback). The state check
        // alone cannot tell two generations apart.
        let mut playback = self.playback.lock();
        if self.speech_generation.load(Ordering::Acquire) != generation
            || self.state.current() != PipelineState::Speaking
        {
            drop(playback);
            return Err(WroneError::Cancelled(
                "speech was cancelled before playback".into(),
            ));
        }
        let handle = match self.sink.play(&audio) {
            Ok(handle) => handle,
            Err(err) => {
                // The generation still matches and we hold the playback lock,
                // so this `Speaking` belongs to this call: returning to Idle
                // cannot clobber a concurrent stop or a newer speech.
                let _ = self.state.transition(PipelineState::Idle);
                drop(playback);
                return Err(err);
            }
        };
        *playback = Some(handle);
        drop(playback);
        self.state.emit(CoreEvent::PlaybackStateChanged {
            state: PlaybackState::Playing,
        });
        Ok(())
    }

    /// Advance and return the current speech generation. Called on every entry
    /// into `Speaking`; `stop_speaking` advances it as well. A synthesis may
    /// only start playback while its captured generation is still current.
    fn next_speech_generation(&self) -> u64 {
        self.speech_generation.fetch_add(1, Ordering::AcqRel) + 1
    }

    /// Return to `Idle` after a failed synthesis without clobbering a state or
    /// a newer speech that took over while this synthesis was running.
    fn abort_speech_state(&self, generation: u64) {
        let _playback = self.playback.lock();
        if self.speech_generation.load(Ordering::Acquire) == generation
            && self.state.current() == PipelineState::Speaking
        {
            let _ = self.state.transition(PipelineState::Idle);
        }
    }

    pub fn stop_speaking(&self) -> Result<()> {
        // Hold the playback lock across the state transition. Otherwise a
        // synthesis finishing concurrently can observe `Speaking`, install a
        // fresh handle and start audio just after `stop_speaking` took the
        // old (absent) handle, leaving sound playing while the pipeline
        // reports Idle (R4).
        let mut playback = self.playback.lock();
        // Invalidate every synthesis that started before this stop. The
        // generation check in `speak_text` runs under the same lock, so a
        // synthesis returning after this point cannot install playback.
        self.speech_generation.fetch_add(1, Ordering::AcqRel);
        let handle_result = match playback.take() {
            Some(mut handle) => handle.stop(),
            None => Ok(()),
        };
        let sink_result = self.sink.stop();
        let state_result = if self.state.current() == PipelineState::Speaking {
            self.state.transition(PipelineState::Idle)
        } else {
            Ok(())
        };
        drop(playback);
        state_result?;
        self.state.emit(CoreEvent::PlaybackStateChanged {
            state: PlaybackState::Idle,
        });
        handle_result?;
        sink_result?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use std::sync::atomic::AtomicUsize;
    use std::time::Instant;
    use wrone_asr::mock::MockAsr;
    use wrone_audio::NullSink;
    use wrone_foundation::contracts::{AudioBuffer, TtsQuality};
    use wrone_llm::mock::MockRewriter;
    use wrone_tts::mock::MockTts;

    fn pipeline(rewriter: MockRewriter) -> Pipeline {
        pipeline_with(WroneConfig::default(), Arc::new(rewriter), None)
    }

    fn pipeline_with(
        config: WroneConfig,
        rewriter: Arc<dyn TextRewriter>,
        finalizer: Option<Arc<dyn AsrFinalizer>>,
    ) -> Pipeline {
        Pipeline::new(
            config,
            PipelineDeps {
                asr: Arc::new(MockAsr::new("你好世界", "你好")),
                rewriter,
                tts: Arc::new(MockTts::new()),
                sink: Arc::new(NullSink),
                finalizer,
                tts_factory: None,
            },
        )
    }

    struct FakeSource {
        chunks: Vec<AudioChunk>,
        index: usize,
        rate: u32,
    }

    impl FakeSource {
        fn with_speech() -> Self {
            Self {
                chunks: vec![AudioChunk::new(16_000, vec![0.1; 320]).unwrap()],
                index: 0,
                rate: 16_000,
            }
        }
    }

    impl AudioSource for FakeSource {
        fn sample_rate(&self) -> u32 {
            self.rate
        }

        fn read_chunk(&mut self) -> Result<AudioChunk> {
            if let Some(chunk) = self.chunks.get(self.index) {
                self.index += 1;
                Ok(chunk.clone())
            } else {
                Ok(AudioChunk::empty(self.rate))
            }
        }
    }

    struct FixedFinalizer {
        text: &'static str,
        delay: Duration,
        fail: bool,
        calls: Arc<AtomicUsize>,
    }

    impl FixedFinalizer {
        fn new(text: &'static str, delay: Duration) -> Self {
            Self {
                text,
                delay,
                fail: false,
                calls: Arc::new(AtomicUsize::new(0)),
            }
        }

        fn failing(delay: Duration) -> Self {
            Self {
                text: "",
                delay,
                fail: true,
                calls: Arc::new(AtomicUsize::new(0)),
            }
        }
    }

    impl AsrFinalizer for FixedFinalizer {
        fn finalize(&self, _audio: &AudioChunk, _budget: Duration) -> Result<FinalPassOutcome> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if !self.delay.is_zero() {
                std::thread::sleep(self.delay);
            }
            if self.fail {
                return Err(WroneError::Asr("simulated second-pass failure".into()));
            }
            Ok(FinalPassOutcome {
                transcript: Transcript::final_text(self.text),
                used_second_pass: true,
                reason: None,
            })
        }
    }

    #[tokio::test]
    async fn second_pass_is_used_and_rewritten() {
        let finalizer = Arc::new(FixedFinalizer::new("你好，世界", Duration::ZERO));
        let pipeline = pipeline_with(
            WroneConfig::default(),
            Arc::new(MockRewriter::success("你好，世界！")),
            Some(finalizer.clone()),
        );
        let mut source = FakeSource::with_speech();
        let outcome = pipeline.transcribe_source(&mut source).unwrap();
        assert!(outcome.used_second_pass);
        assert_eq!(outcome.transcript.text, "你好，世界");
        assert_eq!(finalizer.calls.load(Ordering::SeqCst), 1);
        assert_eq!(pipeline.state(), PipelineState::Finalizing);

        let result = pipeline
            .process_transcript(outcome.transcript)
            .await
            .unwrap();
        assert_eq!(result.text, "你好，世界！");
        assert!(result.used_llm);
        assert_eq!(pipeline.state(), PipelineState::Idle);

        pipeline.speak_text("完成").unwrap();
        assert_eq!(pipeline.state(), PipelineState::Speaking);
        pipeline.stop_speaking().unwrap();
        assert_eq!(pipeline.state(), PipelineState::Idle);
    }

    #[tokio::test]
    async fn second_pass_failure_falls_back_to_streaming_final() {
        let pipeline = pipeline_with(
            WroneConfig::default(),
            Arc::new(MockRewriter::success("unused")),
            Some(Arc::new(FixedFinalizer::failing(Duration::ZERO))),
        );
        let mut source = FakeSource::with_speech();
        let outcome = pipeline.transcribe_source(&mut source).unwrap();
        assert!(!outcome.used_second_pass);
        assert_eq!(outcome.transcript.text, "你好世界");
        assert!(
            outcome
                .reason
                .as_deref()
                .unwrap_or_default()
                .contains("second pass failed")
        );

        let result = pipeline
            .process_transcript(outcome.transcript)
            .await
            .unwrap();
        assert_eq!(result.text, "你好世界");
        assert_eq!(pipeline.state(), PipelineState::Idle);
    }

    #[tokio::test]
    async fn second_pass_timeout_respects_budget() {
        let audio = AudioChunk::new(16_000, vec![0.1; 160]).unwrap();
        let finalizer = Arc::new(FixedFinalizer::new(
            "迟到的结果",
            Duration::from_millis(250),
        ));
        let pipeline = pipeline_with(
            WroneConfig::default(),
            Arc::new(MockRewriter::success("unused")),
            Some(finalizer),
        );

        let started = Instant::now();
        let outcome = pipeline.finalize_transcript_with_budget(
            Transcript::final_text("流式结果"),
            &audio.samples,
            audio.sample_rate,
            50,
        );
        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_millis(150),
            "timeout must not wait for the slow worker: {elapsed:?}"
        );
        assert!(!outcome.used_second_pass);
        assert_eq!(outcome.transcript.text, "流式结果");
        assert!(
            outcome
                .reason
                .as_deref()
                .unwrap_or_default()
                .contains("timed out")
        );
    }

    struct SlowFinalizer {
        delay: Duration,
    }

    impl AsrFinalizer for SlowFinalizer {
        fn finalize(&self, _audio: &AudioChunk, _budget: Duration) -> Result<FinalPassOutcome> {
            std::thread::sleep(self.delay);
            Ok(FinalPassOutcome {
                transcript: Transcript::final_text("迟到的二次结果"),
                used_second_pass: true,
                reason: None,
            })
        }
    }

    #[test]
    fn partials_are_not_blocked_by_the_second_pass() {
        let pipeline = Arc::new(pipeline_with(
            WroneConfig::default(),
            Arc::new(MockRewriter::success("unused")),
            Some(Arc::new(SlowFinalizer {
                delay: Duration::from_millis(300),
            })),
        ));
        let mut events = pipeline.subscribe();
        let worker = Arc::clone(&pipeline);
        let handle = std::thread::spawn(move || {
            let mut source = FakeSource::with_speech();
            worker.transcribe_source(&mut source).map(|_| ())
        });

        // The second pass sleeps for 300 ms; the partial hypothesis must be
        // observable long before the finalizer returns.
        let deadline = Instant::now() + Duration::from_millis(200);
        let mut partial = None;
        while Instant::now() < deadline && partial.is_none() {
            match events.try_recv() {
                Ok(CoreEvent::PartialText { text }) => partial = Some(text),
                Ok(_) => {}
                Err(_) => std::thread::sleep(Duration::from_millis(5)),
            }
        }
        assert_eq!(partial.as_deref(), Some("你好"));
        handle.join().unwrap().unwrap();
        assert_eq!(pipeline.state(), PipelineState::Finalizing);
        pipeline.cancel().unwrap();
    }

    #[tokio::test]
    async fn fast_quality_skips_finalizer() {
        let mut config = WroneConfig::default();
        config.asr.quality = wrone_foundation::contracts::AsrQuality::Fast;
        let finalizer = Arc::new(FixedFinalizer::new("不应出现", Duration::ZERO));
        let pipeline = pipeline_with(
            config,
            Arc::new(MockRewriter::success("unused")),
            Some(finalizer.clone()),
        );
        let mut source = FakeSource::with_speech();
        let outcome = pipeline.transcribe_source(&mut source).unwrap();
        assert!(!outcome.used_second_pass);
        assert_eq!(outcome.transcript.text, "你好世界");
        assert_eq!(finalizer.calls.load(Ordering::SeqCst), 0);
        pipeline.cancel().unwrap();
    }

    struct DelayedRewriter {
        delay: Duration,
        text: String,
    }

    #[async_trait]
    impl TextRewriter for DelayedRewriter {
        fn name(&self) -> &str {
            "delayed"
        }

        async fn rewrite(&self, _request: RewriteRequest) -> Result<RewriteResult> {
            tokio::time::sleep(self.delay).await;
            Ok(RewriteResult {
                text: self.text.clone(),
                used_llm: true,
                reason: None,
            })
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn cancel_during_rewrite_does_not_commit() {
        let pipeline = pipeline_with(
            WroneConfig::default(),
            Arc::new(DelayedRewriter {
                delay: Duration::from_millis(100),
                text: "不应提交".into(),
            }),
            None,
        );
        pipeline.begin_dictation().unwrap();
        pipeline.finish_listening().unwrap();
        let mut events = pipeline.subscribe();

        let process = pipeline.process_transcript(Transcript::final_text("你好世界"));
        let cancel = async {
            tokio::time::sleep(Duration::from_millis(20)).await;
            pipeline.cancel().unwrap();
        };
        let (result, ()) = tokio::join!(process, cancel);

        assert!(matches!(result, Err(WroneError::Cancelled(_))));
        assert_eq!(pipeline.state(), PipelineState::Idle);
        let mut committed = false;
        while let Ok(event) = events.try_recv() {
            if matches!(event, CoreEvent::FinalText { .. }) {
                committed = true;
            }
        }
        assert!(!committed, "cancelled dictation must not commit text");
    }

    #[test]
    fn cancel_in_listening_and_finalizing_returns_idle() {
        let pipeline = pipeline(MockRewriter::success("x"));
        pipeline.begin_dictation().unwrap();
        pipeline.cancel().unwrap();
        assert_eq!(pipeline.state(), PipelineState::Idle);

        pipeline.begin_dictation().unwrap();
        pipeline.finish_listening().unwrap();
        pipeline.cancel().unwrap();
        assert_eq!(pipeline.state(), PipelineState::Idle);
    }

    #[test]
    fn second_dictation_is_busy_and_can_restart_after_cancel() {
        let pipeline = pipeline(MockRewriter::success("x"));
        pipeline.begin_dictation().unwrap();
        let err = pipeline.begin_dictation().unwrap_err();
        assert!(matches!(err, WroneError::Busy(_)));
        pipeline.cancel().unwrap();
        pipeline.begin_dictation().unwrap();
        pipeline.cancel().unwrap();
        assert_eq!(pipeline.state(), PipelineState::Idle);
    }

    #[test]
    fn speaking_is_stopped_when_dictation_starts() {
        let pipeline = pipeline(MockRewriter::success("x"));
        pipeline.speak_text("hello").unwrap();
        assert_eq!(pipeline.state(), PipelineState::Speaking);
        pipeline.begin_dictation().unwrap();
        assert_eq!(pipeline.state(), PipelineState::Listening);
        pipeline.cancel().unwrap();
    }

    #[test]
    fn speaking_while_dictating_is_busy() {
        let pipeline = pipeline(MockRewriter::success("x"));
        pipeline.begin_dictation().unwrap();
        let err = pipeline.speak_text("nope").unwrap_err();
        assert!(matches!(err, WroneError::Busy(_)));
        pipeline.cancel().unwrap();
    }

    #[tokio::test]
    async fn uses_valid_llm_output() {
        let pipeline = pipeline(MockRewriter::success("你好，世界。"));
        pipeline.begin_dictation().unwrap();
        pipeline.finish_listening().unwrap();
        let result = pipeline
            .process_transcript(Transcript::final_text("你好世界"))
            .await
            .unwrap();
        assert_eq!(result.text, "你好，世界。");
        assert!(result.used_llm);
        assert_eq!(pipeline.state(), PipelineState::Idle);
    }

    #[tokio::test]
    async fn falls_back_when_llm_fails() {
        let pipeline = pipeline(MockRewriter::failure("boom"));
        pipeline.begin_dictation().unwrap();
        pipeline.finish_listening().unwrap();
        let result = pipeline
            .process_transcript(Transcript::final_text("你好世界"))
            .await
            .unwrap();
        assert_eq!(result.text, "你好世界");
        assert!(!result.used_llm);
    }

    #[tokio::test]
    async fn falls_back_when_llm_answers_instead_of_rewriting() {
        let pipeline = pipeline(MockRewriter::success("作为一个AI，我不能这样做。"));
        pipeline.begin_dictation().unwrap();
        pipeline.finish_listening().unwrap();
        let result = pipeline
            .process_transcript(Transcript::final_text("帮我整理一下"))
            .await
            .unwrap();
        assert_eq!(result.text, "帮我整理一下");
        assert!(!result.used_llm);
    }

    #[tokio::test]
    async fn empty_transcript_does_not_call_llm() {
        let pipeline = pipeline(MockRewriter::success("should not appear"));
        pipeline.begin_dictation().unwrap();
        pipeline.finish_listening().unwrap();
        let result = pipeline
            .process_transcript(Transcript::final_text("   "))
            .await
            .unwrap();
        assert!(result.text.is_empty());
        assert_eq!(pipeline.state(), PipelineState::Idle);
        // The single-flight guard must be released too.
        pipeline.begin_dictation().unwrap();
        pipeline.cancel().unwrap();
    }

    #[test]
    fn speak_and_stop_return_to_idle() {
        let pipeline = pipeline(MockRewriter::success("x"));
        pipeline.speak_text("hello").unwrap();
        assert_eq!(pipeline.state(), PipelineState::Speaking);
        pipeline.stop_speaking().unwrap();
        assert_eq!(pipeline.state(), PipelineState::Idle);
    }

    #[test]
    fn transcribe_source_reaches_finalizing() {
        let pipeline = pipeline(MockRewriter::success("x"));
        let mut source = FakeSource::with_speech();
        let outcome = pipeline.transcribe_source(&mut source).unwrap();
        assert_eq!(outcome.transcript.text, "你好世界");
        assert_eq!(pipeline.state(), PipelineState::Finalizing);
        pipeline.cancel().unwrap();
    }

    #[test]
    fn asr_failure_returns_to_idle_and_releases_the_guard() {
        struct BrokenSource;
        impl AudioSource for BrokenSource {
            fn sample_rate(&self) -> u32 {
                16_000
            }
            fn read_chunk(&mut self) -> Result<AudioChunk> {
                Err(WroneError::Audio("device disappeared".into()))
            }
        }

        let pipeline = pipeline(MockRewriter::success("x"));
        let mut source = BrokenSource;
        assert!(pipeline.transcribe_source(&mut source).is_err());
        assert_eq!(pipeline.state(), PipelineState::Idle);
        pipeline.begin_dictation().unwrap();
        pipeline.cancel().unwrap();
    }

    #[tokio::test]
    async fn commit_releases_the_guard_for_continuous_restart() {
        // W-038: the IBus engine starts the next utterance as soon as it sees
        // the Idle state event, so the single-flight guard must already be
        // free when that event is announced. `process_transcript` clears the
        // guard before the Idle broadcast; this test pins the observable
        // result (a restart succeeds immediately after a commit).
        let mut config = WroneConfig::default();
        config.llm.enabled = false;
        let pipeline = pipeline_with(config, Arc::new(MockRewriter::success("unused")), None);
        pipeline.begin_dictation().unwrap();
        pipeline.finish_listening().unwrap();
        pipeline
            .process_transcript(Transcript::final_text("第一句"))
            .await
            .unwrap();
        pipeline.begin_dictation().unwrap();
        pipeline.cancel().unwrap();
    }

    #[tokio::test]
    async fn empty_continuous_sentence_clears_preedit_without_committing() {
        let mut config = WroneConfig::default();
        config.llm.enabled = false;
        let pipeline = Pipeline::new(
            config,
            PipelineDeps {
                asr: Arc::new(MockAsr::new("", "stale partial")),
                rewriter: Arc::new(MockRewriter::success("unused")),
                tts: Arc::new(MockTts::new()),
                sink: Arc::new(NullSink),
                finalizer: None,
                tts_factory: None,
            },
        );
        let mut events = pipeline.subscribe();

        pipeline.begin_dictation().unwrap();
        let mut session = pipeline.begin_stream_in_session(16_000).unwrap();
        pipeline
            .accept_stream(
                &mut session,
                &AudioChunk::new(16_000, vec![0.1; 320]).unwrap(),
            )
            .unwrap();
        let outcome = pipeline.finish_stream_continuous(session).unwrap();
        assert!(outcome.transcript.text.is_empty());
        assert!(
            pipeline
                .process_transcript_continuous(outcome.transcript)
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(pipeline.state(), PipelineState::Listening);

        let mut cleared = false;
        while let Ok(event) = events.try_recv() {
            if let CoreEvent::FinalText { text, .. } = event {
                assert!(text.is_empty());
                cleared = true;
            }
        }
        assert!(cleared, "an empty sentence must clear stale preedit");
        assert!(pipeline.latest_transcript().is_none());

        pipeline.end_continuous().unwrap();
        assert_eq!(pipeline.state(), PipelineState::Idle);
    }

    #[tokio::test]
    async fn history_is_bounded_and_keeps_latest() {
        let mut config = WroneConfig::default();
        config.llm.enabled = false;
        config.privacy.history_limit = 20;
        let pipeline = pipeline_with(config, Arc::new(MockRewriter::success("unused")), None);
        for i in 0..25 {
            pipeline.begin_dictation().unwrap();
            pipeline.finish_listening().unwrap();
            let result = pipeline
                .process_transcript(Transcript::final_text(format!("句子{i}")))
                .await
                .unwrap();
            assert_eq!(result.text, format!("句子{i}"));
        }
        let history = pipeline.history();
        assert_eq!(history.len(), 20);
        assert_eq!(history[0].text, "句子24");
        assert_eq!(history[19].text, "句子5");
        assert_eq!(pipeline.latest_transcript().as_deref(), Some("句子24"));
    }

    #[test]
    fn tts_failure_returns_to_idle() {
        struct BrokenTts;
        impl TtsEngine for BrokenTts {
            fn name(&self) -> &str {
                "broken"
            }
            fn sample_rate(&self) -> u32 {
                24_000
            }
            fn synthesize(&self, _request: &TtsRequest) -> Result<AudioBuffer> {
                Err(WroneError::Tts("no voice".into()))
            }
        }

        let pipeline = Pipeline::new(
            WroneConfig::default(),
            PipelineDeps {
                asr: Arc::new(MockAsr::new("a", "b")),
                rewriter: Arc::new(MockRewriter::success("x")),
                tts: Arc::new(BrokenTts),
                sink: Arc::new(NullSink),
                finalizer: None,
                tts_factory: None,
            },
        );
        assert!(pipeline.speak_text("hello").is_err());
        assert_eq!(pipeline.state(), PipelineState::Idle);
    }

    struct NamedTts(&'static str);

    impl TtsEngine for NamedTts {
        fn name(&self) -> &str {
            self.0
        }

        fn sample_rate(&self) -> u32 {
            24_000
        }

        fn synthesize(&self, _request: &TtsRequest) -> Result<AudioBuffer> {
            Ok(AudioBuffer {
                sample_rate: 24_000,
                samples: vec![0.0; 16],
            })
        }
    }

    fn pipeline_with_factory(config: WroneConfig, factory: TtsFactory) -> Pipeline {
        Pipeline::new(
            config,
            PipelineDeps {
                asr: Arc::new(MockAsr::new("你好世界", "你好")),
                rewriter: Arc::new(MockRewriter::success("你好，世界。")),
                tts: Arc::new(NamedTts("initial")),
                sink: Arc::new(NullSink),
                finalizer: None,
                tts_factory: Some(factory),
            },
        )
    }

    fn persist_ok() -> impl FnOnce(&WroneConfig) -> Result<()> {
        |_config| Ok(())
    }

    async fn commit_transcript(pipeline: &Pipeline, text: &str) {
        pipeline.begin_dictation().unwrap();
        pipeline.finish_listening().unwrap();
        let result = pipeline
            .process_transcript(Transcript::final_text(text))
            .await
            .unwrap();
        assert_eq!(result.text, text);
    }

    #[test]
    fn apply_config_merges_hot_fields_and_persists_the_full_document() {
        let pipeline = pipeline(MockRewriter::success("unused"));
        let mut desired = pipeline.config();
        desired.tts.speed = 1.25;
        desired.asr.endpoint_silence_ms = 900;
        let persisted = std::sync::Mutex::new(None);

        let result = pipeline
            .apply_config(desired.clone(), |config| {
                *persisted.lock().unwrap() = Some(config.clone());
                Ok(())
            })
            .unwrap();

        assert_eq!(
            result.applied,
            vec![
                "asr.endpoint_silence_ms".to_string(),
                "tts.speed".to_string()
            ]
        );
        assert!(result.restart_required.is_empty());
        assert!(result.notices.is_empty());
        let effective = pipeline.config();
        assert!((effective.tts.speed - 1.25).abs() < f32::EPSILON);
        assert_eq!(effective.asr.endpoint_silence_ms, 900);
        // The file receives the complete desired document, including fields
        // whose effect is deferred.
        let persisted = persisted.lock().unwrap().clone().unwrap();
        assert_eq!(persisted, desired);
    }

    #[test]
    fn apply_config_persists_restart_required_fields_without_using_them() {
        let pipeline = pipeline(MockRewriter::success("unused"));
        let mut desired = pipeline.config();
        desired.audio.sample_rate = 48_000;
        desired.llm.timeout_ms = 900;
        let persisted = std::sync::Mutex::new(None);

        let result = pipeline
            .apply_config(desired, |config| {
                *persisted.lock().unwrap() = Some(config.clone());
                Ok(())
            })
            .unwrap();

        assert!(result.applied.is_empty());
        assert_eq!(
            result.restart_required,
            vec![
                "audio.sample_rate".to_string(),
                "llm.timeout_ms".to_string()
            ]
        );
        let effective = pipeline.config();
        assert_eq!(effective.audio.sample_rate, 16_000);
        assert_eq!(effective.llm.timeout_ms, 1_500);
        let persisted = persisted.lock().unwrap().clone().unwrap();
        assert_eq!(persisted.audio.sample_rate, 48_000);
        assert_eq!(persisted.llm.timeout_ms, 900);
    }

    #[test]
    fn apply_config_persistence_failure_keeps_the_old_configuration() {
        let pipeline = pipeline(MockRewriter::success("unused"));
        let before = pipeline.config();
        let mut desired = before.clone();
        desired.tts.speed = 0.75;

        let err = pipeline
            .apply_config(desired, |_config| {
                Err(WroneError::Config("disk full".into()))
            })
            .unwrap_err();

        assert!(matches!(err, WroneError::Config(_)), "{err:?}");
        assert_eq!(pipeline.config(), before);
    }

    #[test]
    fn apply_config_invalid_document_is_rejected_before_persisting() {
        let pipeline = pipeline(MockRewriter::success("unused"));
        let before = pipeline.config();
        let mut desired = before.clone();
        desired.audio.sample_rate = 1;
        let persisted = AtomicBool::new(false);

        let err = pipeline
            .apply_config(desired, |_config| {
                persisted.store(true, Ordering::SeqCst);
                Ok(())
            })
            .unwrap_err();

        assert!(matches!(err, WroneError::Config(_)), "{err:?}");
        assert!(!persisted.load(Ordering::SeqCst));
        assert_eq!(pipeline.config(), before);
    }

    #[test]
    fn apply_config_rebuilds_tts_and_surfaces_policy_notices() {
        let pipeline = pipeline_with_factory(
            WroneConfig::default(),
            Arc::new(|desired: &WroneConfig| {
                assert_eq!(desired.tts.quality, TtsQuality::High);
                Ok(TtsBuild {
                    engine: Arc::new(NamedTts("rebuilt")),
                    notices: vec!["auto downgraded to balanced".into()],
                })
            }),
        );
        let mut desired = pipeline.config();
        desired.tts.quality = TtsQuality::High;

        let result = pipeline.apply_config(desired, persist_ok()).unwrap();

        assert_eq!(result.applied, vec!["tts.quality".to_string()]);
        assert_eq!(result.notices, vec!["auto downgraded to balanced"]);
        assert_eq!(pipeline.tts_name(), "rebuilt");
    }

    #[test]
    fn apply_config_rejected_tts_rebuild_keeps_the_old_engine() {
        let pipeline = pipeline_with_factory(
            WroneConfig::default(),
            Arc::new(|_desired: &WroneConfig| {
                Err(WroneError::Tts("HQ backend unavailable".into()))
            }),
        );
        let before = pipeline.config();
        let mut desired = before.clone();
        desired.tts.quality = TtsQuality::High;
        let persisted = AtomicBool::new(false);

        let err = pipeline
            .apply_config(desired, |_config| {
                persisted.store(true, Ordering::SeqCst);
                Ok(())
            })
            .unwrap_err();

        assert!(matches!(err, WroneError::Tts(_)), "{err:?}");
        assert!(!persisted.load(Ordering::SeqCst));
        assert_eq!(pipeline.config(), before);
        assert_eq!(pipeline.tts_name(), "initial");
    }

    #[test]
    fn apply_config_quality_change_without_factory_is_unsupported() {
        let pipeline = pipeline(MockRewriter::success("unused"));
        let before = pipeline.config();
        let mut desired = before.clone();
        desired.tts.quality = TtsQuality::High;

        let err = pipeline.apply_config(desired, persist_ok()).unwrap_err();

        assert!(matches!(err, WroneError::Unsupported(_)), "{err:?}");
        assert_eq!(pipeline.config(), before);
    }

    #[test]
    fn apply_config_is_busy_while_listening() {
        let pipeline = pipeline(MockRewriter::success("unused"));
        pipeline.begin_dictation().unwrap();
        let before = pipeline.config();
        let mut desired = before.clone();
        desired.tts.speed = 1.25;
        let persisted = AtomicBool::new(false);

        let err = pipeline
            .apply_config(desired, |_config| {
                persisted.store(true, Ordering::SeqCst);
                Ok(())
            })
            .unwrap_err();

        assert!(matches!(err, WroneError::Busy(_)), "{err:?}");
        assert!(!persisted.load(Ordering::SeqCst));
        assert_eq!(pipeline.config(), before);
        pipeline.cancel().unwrap();
    }

    #[test]
    fn apply_config_is_busy_while_speaking() {
        let pipeline = pipeline(MockRewriter::success("unused"));
        pipeline.speak_text("hello").unwrap();
        let before = pipeline.config();
        let mut desired = before.clone();
        desired.tts.speed = 1.25;

        let err = pipeline.apply_config(desired, persist_ok()).unwrap_err();

        assert!(matches!(err, WroneError::Busy(_)), "{err:?}");
        assert_eq!(pipeline.config(), before);
        pipeline.stop_speaking().unwrap();
    }

    #[tokio::test]
    async fn apply_config_disabling_retention_clears_history_and_stops_recording() {
        let mut config = WroneConfig::default();
        config.llm.enabled = false;
        let pipeline = pipeline_with(config, Arc::new(MockRewriter::success("unused")), None);
        commit_transcript(&pipeline, "第一句").await;
        assert_eq!(pipeline.history().len(), 1);

        let mut desired = pipeline.config();
        desired.privacy.retain_history = false;
        let result = pipeline.apply_config(desired, persist_ok()).unwrap();

        assert_eq!(result.applied, vec!["privacy.retain_history".to_string()]);
        assert!(pipeline.history().is_empty());

        commit_transcript(&pipeline, "第二句").await;
        assert!(pipeline.history().is_empty());
        // The explicit tray action may read the single most recent utterance
        // even with retention disabled; no list is kept and nothing persists.
        assert_eq!(pipeline.latest_transcript().as_deref(), Some("第二句"));
    }

    #[tokio::test]
    async fn apply_config_reenabling_retention_uses_the_current_limit_until_restart() {
        let mut config = WroneConfig::default();
        config.llm.enabled = false;
        config.privacy.retain_history = false;
        let pipeline = pipeline_with(config, Arc::new(MockRewriter::success("unused")), None);

        let mut desired = pipeline.config();
        desired.privacy.retain_history = true;
        desired.privacy.history_limit = 2;
        let result = pipeline.apply_config(desired, persist_ok()).unwrap();

        assert!(
            result
                .applied
                .iter()
                .any(|key| key == "privacy.retain_history"),
            "{result:?}"
        );
        assert!(
            result
                .restart_required
                .iter()
                .any(|key| key == "privacy.history_limit"),
            "{result:?}"
        );
        // The submitted limit is persisted for the next start; this process
        // keeps using the limit that was effective when it started (100).
        assert_eq!(pipeline.config().privacy.history_limit, 100);
        for text in ["一", "二", "三"] {
            commit_transcript(&pipeline, text).await;
        }
        let history = pipeline.history();
        assert_eq!(history.len(), 3);
        assert_eq!(history[0].text, "三");
    }

    #[derive(Default)]
    struct RecordingTts {
        requests: parking_lot::Mutex<Vec<TtsRequest>>,
    }

    impl TtsEngine for RecordingTts {
        fn name(&self) -> &str {
            "recording"
        }

        fn sample_rate(&self) -> u32 {
            24_000
        }

        fn synthesize(&self, request: &TtsRequest) -> Result<AudioBuffer> {
            self.requests.lock().push(request.clone());
            Ok(AudioBuffer {
                sample_rate: 24_000,
                samples: vec![0.0; 16],
            })
        }
    }

    fn pipeline_with_tts(config: WroneConfig, tts: Arc<RecordingTts>) -> Pipeline {
        Pipeline::new(
            config,
            PipelineDeps {
                asr: Arc::new(MockAsr::new("你好世界", "你好")),
                rewriter: Arc::new(MockRewriter::success("unused")),
                tts,
                sink: Arc::new(NullSink),
                finalizer: None,
                tts_factory: None,
            },
        )
    }

    #[test]
    fn hot_apply_values_reach_the_next_dictation_and_tts_request() {
        let tts = Arc::new(RecordingTts::default());
        let pipeline = pipeline_with_tts(WroneConfig::default(), Arc::clone(&tts));
        let mut desired = pipeline.config();
        desired.asr.endpoint_silence_ms = 700;
        desired.tts.voice = Some("en".into());
        desired.tts.speed = 1.25;
        desired.privacy.log_transcripts = true;
        desired.privacy.retain_history = false;

        let result = pipeline.apply_config(desired, persist_ok()).unwrap();

        assert_eq!(
            result.applied,
            vec![
                "asr.endpoint_silence_ms".to_string(),
                "privacy.log_transcripts".to_string(),
                "privacy.retain_history".to_string(),
                "tts.speed".to_string(),
                "tts.voice".to_string(),
            ]
        );
        let effective = pipeline.config();
        assert_eq!(effective.asr.endpoint_silence_ms, 700);
        assert_eq!(effective.tts.voice.as_deref(), Some("en"));
        assert!(effective.privacy.log_transcripts);
        assert!(!effective.privacy.retain_history);
        assert!(pipeline.history().is_empty());

        pipeline.speak_text("hello").unwrap();
        let requests = tts.requests.lock();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].voice.as_deref(), Some("en"));
        assert!((requests[0].speed - 1.25).abs() < f32::EPSILON);
        drop(requests);
        pipeline.stop_speaking().unwrap();
    }

    #[test]
    fn apply_config_maps_a_missing_tts_model_to_tts() {
        let pipeline = pipeline_with_factory(
            WroneConfig::default(),
            Arc::new(|_desired: &WroneConfig| {
                Err(WroneError::ModelMissing(
                    "kokoro model files are absent".into(),
                ))
            }),
        );
        let before = pipeline.config();
        let mut desired = before.clone();
        desired.tts.quality = TtsQuality::High;

        let err = pipeline.apply_config(desired, persist_ok()).unwrap_err();

        assert!(matches!(err, WroneError::Tts(_)), "{err:?}");
        assert_eq!(pipeline.config(), before);
        assert_eq!(pipeline.tts_name(), "initial");
    }

    #[test]
    fn concurrent_config_updates_are_busy_instead_of_blocking() {
        let pipeline = Arc::new(pipeline(MockRewriter::success("unused")));
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let mut desired = pipeline.config();
        desired.tts.speed = 1.25;

        let first = {
            let pipeline = Arc::clone(&pipeline);
            std::thread::spawn(move || {
                pipeline.apply_config(desired, |_config| {
                    entered_tx.send(()).unwrap();
                    release_rx.recv().unwrap();
                    Ok(())
                })
            })
        };
        entered_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("first update did not reach persistence");

        let mut second = pipeline.config();
        second.tts.speed = 0.75;
        let err = pipeline.apply_config(second, persist_ok()).unwrap_err();
        assert!(matches!(err, WroneError::Busy(_)), "{err:?}");

        release_tx.send(()).unwrap();
        first.join().unwrap().unwrap();
        assert!((pipeline.config().tts.speed - 1.25).abs() < f32::EPSILON);
    }

    #[test]
    fn config_update_succeeds_after_cancelling_dictation() {
        let pipeline = pipeline(MockRewriter::success("unused"));
        pipeline.begin_dictation().unwrap();
        let mut desired = pipeline.config();
        desired.tts.speed = 1.25;
        assert!(matches!(
            pipeline
                .apply_config(desired.clone(), persist_ok())
                .unwrap_err(),
            WroneError::Busy(_)
        ));

        pipeline.cancel().unwrap();
        let result = pipeline.apply_config(desired, persist_ok()).unwrap();
        assert_eq!(result.applied, vec!["tts.speed".to_string()]);
        assert!((pipeline.config().tts.speed - 1.25).abs() < f32::EPSILON);
    }

    struct GatedTts {
        entered: std::sync::mpsc::Sender<()>,
        release: parking_lot::Mutex<std::sync::mpsc::Receiver<()>>,
    }

    impl TtsEngine for GatedTts {
        fn name(&self) -> &str {
            "gated"
        }

        fn sample_rate(&self) -> u32 {
            24_000
        }

        fn synthesize(&self, _request: &TtsRequest) -> Result<AudioBuffer> {
            self.entered.send(()).unwrap();
            self.release.lock().recv().unwrap();
            Ok(AudioBuffer {
                sample_rate: 24_000,
                samples: vec![0.0; 16],
            })
        }
    }

    #[derive(Default)]
    struct CountingSink {
        plays: AtomicUsize,
    }

    impl AudioSink for CountingSink {
        fn play(&self, audio: &AudioBuffer) -> Result<Box<dyn PlaybackHandle>> {
            self.plays.fetch_add(1, Ordering::SeqCst);
            wrone_audio::NullSink.play(audio)
        }

        fn stop(&self) -> Result<()> {
            Ok(())
        }
    }

    #[test]
    fn cancelling_during_synthesis_prevents_playback_and_unblocks_dictation() {
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let sink = Arc::new(CountingSink::default());
        let pipeline = Arc::new(Pipeline::new(
            WroneConfig::default(),
            PipelineDeps {
                asr: Arc::new(MockAsr::new("你好世界", "你好")),
                rewriter: Arc::new(MockRewriter::success("unused")),
                tts: Arc::new(GatedTts {
                    entered: entered_tx,
                    release: parking_lot::Mutex::new(release_rx),
                }),
                sink: Arc::clone(&sink) as Arc<dyn AudioSink>,
                finalizer: None,
                tts_factory: None,
            },
        ));

        let speaker = {
            let pipeline = Arc::clone(&pipeline);
            std::thread::spawn(move || pipeline.speak_text("hello"))
        };
        entered_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("synthesis did not start");

        // A config update lock must not be held during synthesis (R3):
        // dictation must be able to stop speech and enter Listening.
        pipeline.begin_dictation().unwrap();
        assert_eq!(pipeline.state(), PipelineState::Listening);

        release_tx.send(()).unwrap();
        let err = speaker.join().unwrap().unwrap_err();
        assert!(matches!(err, WroneError::Cancelled(_)), "{err:?}");
        assert_eq!(sink.plays.load(Ordering::SeqCst), 0);
        pipeline.cancel().unwrap();
    }

    struct BlockingStopSink {
        plays: AtomicUsize,
        play_entered: std::sync::mpsc::Sender<()>,
        stop_entered: std::sync::mpsc::Sender<()>,
        stop_release: parking_lot::Mutex<std::sync::mpsc::Receiver<()>>,
    }

    impl AudioSink for BlockingStopSink {
        fn play(&self, audio: &AudioBuffer) -> Result<Box<dyn PlaybackHandle>> {
            self.plays.fetch_add(1, Ordering::SeqCst);
            let _ = self.play_entered.send(());
            wrone_audio::NullSink.play(audio)
        }

        fn stop(&self) -> Result<()> {
            self.stop_entered.send(()).unwrap();
            self.stop_release.lock().recv().unwrap();
            Ok(())
        }
    }

    struct FinishingTts {
        entered: std::sync::mpsc::Sender<()>,
        release: parking_lot::Mutex<std::sync::mpsc::Receiver<()>>,
        exited: std::sync::mpsc::Sender<()>,
    }

    impl TtsEngine for FinishingTts {
        fn name(&self) -> &str {
            "finishing"
        }

        fn sample_rate(&self) -> u32 {
            24_000
        }

        fn synthesize(&self, _request: &TtsRequest) -> Result<AudioBuffer> {
            self.entered.send(()).unwrap();
            self.release.lock().recv().unwrap();
            // Sent once synthesis is done and the caller is about to run its
            // post-synthesis check.
            self.exited.send(()).unwrap();
            Ok(AudioBuffer {
                sample_rate: 24_000,
                samples: vec![0.0; 16],
            })
        }
    }

    #[test]
    fn stop_speaking_cannot_race_a_finishing_synthesis_into_playback() {
        let (synth_entered_tx, synth_entered_rx) = std::sync::mpsc::channel();
        let (synth_release_tx, synth_release_rx) = std::sync::mpsc::channel();
        let (synth_exited_tx, synth_exited_rx) = std::sync::mpsc::channel();
        let (play_tx, play_rx) = std::sync::mpsc::channel();
        let (stop_entered_tx, stop_entered_rx) = std::sync::mpsc::channel();
        let (stop_release_tx, stop_release_rx) = std::sync::mpsc::channel();
        let sink = Arc::new(BlockingStopSink {
            plays: AtomicUsize::new(0),
            play_entered: play_tx,
            stop_entered: stop_entered_tx,
            stop_release: parking_lot::Mutex::new(stop_release_rx),
        });
        let pipeline = Arc::new(Pipeline::new(
            WroneConfig::default(),
            PipelineDeps {
                asr: Arc::new(MockAsr::new("你好世界", "你好")),
                rewriter: Arc::new(MockRewriter::success("unused")),
                tts: Arc::new(FinishingTts {
                    entered: synth_entered_tx,
                    release: parking_lot::Mutex::new(synth_release_rx),
                    exited: synth_exited_tx,
                }),
                sink: Arc::clone(&sink) as Arc<dyn AudioSink>,
                finalizer: None,
                tts_factory: None,
            },
        ));

        let speaker = {
            let pipeline = Arc::clone(&pipeline);
            std::thread::spawn(move || pipeline.speak_text("hello"))
        };
        synth_entered_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("synthesis did not start");

        let stopper = {
            let pipeline = Arc::clone(&pipeline);
            std::thread::spawn(move || pipeline.stop_speaking())
        };
        // stop_speaking holds the playback lock while sink.stop() blocks.
        stop_entered_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("stop_speaking did not reach the sink");

        // Let synthesis return. The speaker is now waiting for the playback
        // lock; it must not be able to start audio while stop is blocked.
        synth_release_tx.send(()).unwrap();
        synth_exited_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("synthesis did not return");
        assert!(
            play_rx.recv_timeout(Duration::from_millis(500)).is_err(),
            "a synthesis cancelled by stop_speaking started playback"
        );
        assert_eq!(sink.plays.load(Ordering::SeqCst), 0);

        stop_release_tx.send(()).unwrap();
        let err = speaker.join().unwrap().unwrap_err();
        assert!(matches!(err, WroneError::Cancelled(_)), "{err:?}");
        stopper.join().unwrap().unwrap();
        assert_eq!(sink.plays.load(Ordering::SeqCst), 0);
        assert_eq!(pipeline.state(), PipelineState::Idle);
    }

    struct FirstGatedTts {
        texts: parking_lot::Mutex<Vec<String>>,
        entered: std::sync::mpsc::Sender<()>,
        release: parking_lot::Mutex<std::sync::mpsc::Receiver<()>>,
    }

    impl TtsEngine for FirstGatedTts {
        fn name(&self) -> &str {
            "first-gated"
        }

        fn sample_rate(&self) -> u32 {
            24_000
        }

        fn synthesize(&self, request: &TtsRequest) -> Result<AudioBuffer> {
            let is_first = {
                let mut texts = self.texts.lock();
                texts.push(request.text.clone());
                texts.len() == 1
            };
            if is_first {
                self.entered.send(()).unwrap();
                self.release.lock().recv().unwrap();
            }
            Ok(AudioBuffer {
                sample_rate: 24_000,
                samples: vec![0.0; 16],
            })
        }
    }

    #[test]
    fn cancelled_synthesis_cannot_play_over_a_newer_speech() {
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let sink = Arc::new(CountingSink::default());
        let pipeline = Arc::new(Pipeline::new(
            WroneConfig::default(),
            PipelineDeps {
                asr: Arc::new(MockAsr::new("你好世界", "你好")),
                rewriter: Arc::new(MockRewriter::success("unused")),
                tts: Arc::new(FirstGatedTts {
                    texts: parking_lot::Mutex::new(Vec::new()),
                    entered: entered_tx,
                    release: parking_lot::Mutex::new(release_rx),
                }),
                sink: Arc::clone(&sink) as Arc<dyn AudioSink>,
                finalizer: None,
                tts_factory: None,
            },
        ));

        let first = {
            let pipeline = Arc::clone(&pipeline);
            std::thread::spawn(move || pipeline.speak_text("first"))
        };
        entered_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("the first synthesis did not start");

        // Cancel the first utterance while its synthesis is still running,
        // then start a newer one before the cancelled synthesis returns.
        pipeline.stop_speaking().unwrap();
        assert_eq!(pipeline.state(), PipelineState::Idle);
        pipeline.speak_text("second").unwrap();
        assert_eq!(pipeline.state(), PipelineState::Speaking);
        assert_eq!(sink.plays.load(Ordering::SeqCst), 1);

        release_tx.send(()).unwrap();
        let err = first.join().unwrap().unwrap_err();
        assert!(matches!(err, WroneError::Cancelled(_)), "{err:?}");
        // The stale synthesis neither started nor stopped the newer playback.
        assert_eq!(sink.plays.load(Ordering::SeqCst), 1);
        assert_eq!(pipeline.state(), PipelineState::Speaking);

        pipeline.stop_speaking().unwrap();
    }

    #[test]
    fn stop_returns_quickly_while_hq_synthesis_is_still_running() {
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let sink = Arc::new(CountingSink::default());
        let pipeline = Arc::new(Pipeline::new(
            WroneConfig::default(),
            PipelineDeps {
                asr: Arc::new(MockAsr::new("你好世界", "你好")),
                rewriter: Arc::new(MockRewriter::success("unused")),
                tts: Arc::new(FirstGatedTts {
                    texts: parking_lot::Mutex::new(Vec::new()),
                    entered: entered_tx,
                    release: parking_lot::Mutex::new(release_rx),
                }),
                sink: Arc::clone(&sink) as Arc<dyn AudioSink>,
                finalizer: None,
                tts_factory: None,
            },
        ));

        let speaker = {
            let pipeline = Arc::clone(&pipeline);
            std::thread::spawn(move || pipeline.speak_text("slow hq"))
        };
        entered_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("synthesis did not start");

        // The HQ backend is a blocking one-shot child (~10 s). Cancelling
        // must return immediately instead of waiting for that decode.
        let started = Instant::now();
        pipeline.stop_speaking().unwrap();
        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_millis(200),
            "stop_speaking waited {elapsed:?} for a blocked synthesis"
        );
        assert_eq!(pipeline.state(), PipelineState::Idle);
        assert_eq!(sink.plays.load(Ordering::SeqCst), 0);

        release_tx.send(()).unwrap();
        let err = speaker.join().unwrap().unwrap_err();
        assert!(matches!(err, WroneError::Cancelled(_)), "{err:?}");
        assert_eq!(sink.plays.load(Ordering::SeqCst), 0);
    }
}
