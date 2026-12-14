//! Daemon assembly, audio worker and graceful shutdown (W-015).
//!
//! The core never constructs adapters on its own: [`assemble`] validates the
//! configured models, builds the pipeline dependencies and returns an
//! application bundle. [`run_daemon`] then owns the process lifecycle:
//! signals, the IPC socket and the background warmup.
//!
//! Audio capture runs on its own OS thread (F-04). `StopDictation` kills the
//! `pw-record` child through [`CaptureHandle`] so a blocked reader returns
//! immediately, while the streaming ASR session and the second pass stay on
//! that worker thread.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use tracing::{info, warn};
use wrone_audio::{CaptureControl, EndReason, PwRecordSource, SpeechDetector, VadOptions};
use wrone_foundation::config::WroneConfig;
use wrone_foundation::contracts::{AudioChunk, PipelineState};
use wrone_foundation::ipc::DictationMode;
use wrone_foundation::paths::WronePaths;
use wrone_foundation::{Result, WroneError};

use crate::pipeline::Pipeline;

#[cfg(all(feature = "sherpa", feature = "llama"))]
use wrone_tts::cache::TtsCache;
#[cfg(all(feature = "sherpa", feature = "llama"))]
use wrone_tts::sherpa::{KokoroModelPaths, SherpaKokoroTts};
#[cfg(all(feature = "sherpa", feature = "llama"))]
use wrone_tts::{CachedTts, HqConfig, LlamaTtsEngine, TtsEngine};

/// Operations the IPC server and the focus-triggered dictation path share.
/// Implemented by [`Pipeline`] (state only) and by [`DictationDriver`]
/// (state + capture worker).
pub trait DictationOperations: Send + Sync {
    fn start_dictation(&self, mode: DictationMode, raw: bool) -> Result<()>;
    fn stop_dictation(&self) -> Result<()>;
    fn cancel(&self) -> Result<()>;
    fn toggle_dictation(&self) -> Result<()>;
    fn stop_speaking(&self) -> Result<()>;
    fn report_error(&self, message: &str);
    fn state(&self) -> PipelineState;
}

impl DictationOperations for Pipeline {
    fn start_dictation(&self, _mode: DictationMode, _raw: bool) -> Result<()> {
        self.begin_dictation()
    }

    fn stop_dictation(&self) -> Result<()> {
        self.finish_listening()
    }

    fn cancel(&self) -> Result<()> {
        Pipeline::cancel(self)
    }

    fn toggle_dictation(&self) -> Result<()> {
        if self.state() == PipelineState::Listening {
            self.finish_listening()
        } else {
            self.begin_dictation()
        }
    }

    fn stop_speaking(&self) -> Result<()> {
        Pipeline::stop_speaking(self)
    }

    fn report_error(&self, message: &str) {
        Pipeline::report_error(self, message);
    }

    fn state(&self) -> PipelineState {
        Pipeline::state(self)
    }
}

/// Cloneable stop handle for one capture session.
#[derive(Clone)]
pub enum CaptureHandle {
    /// A real `pw-record` child, killed and reaped by [`CaptureControl`].
    Process(CaptureControl),
    /// In-process capture used by the mock daemon and tests.
    Flag(Arc<AtomicBool>),
}

impl CaptureHandle {
    pub fn request_stop(&self) {
        match self {
            Self::Process(control) => control.request_stop(),
            Self::Flag(flag) => flag.store(true, Ordering::Release),
        }
    }
}

/// One blocking capture stream. The audio worker owns it exclusively.
pub trait CaptureSession: Send {
    fn sample_rate(&self) -> u32;
    fn control(&self) -> CaptureHandle;
    fn read_chunk(&mut self) -> Result<AudioChunk>;
}

/// Factory for capture sessions. Opening may shell out (`pw-record`), so it is
/// always called on the audio worker thread.
pub trait CaptureBackend: Send + Sync {
    fn open(&self) -> Result<Box<dyn CaptureSession>>;
}

/// Production capture through `pw-record` (arguments are always an array).
pub struct PwRecordBackend {
    pub program: String,
    pub device: Option<String>,
    pub sample_rate: u32,
}

impl CaptureBackend for PwRecordBackend {
    fn open(&self) -> Result<Box<dyn CaptureSession>> {
        let source = if self.program == wrone_audio::capture::DEFAULT_CAPTURE_COMMAND {
            // Validates the configured device against `pw-dump` before
            // recording from the wrong microphone.
            PwRecordSource::start(self.device.as_deref(), self.sample_rate)?
        } else {
            PwRecordSource::start_with_command(
                &self.program,
                self.device.as_deref(),
                self.sample_rate,
            )?
        };
        Ok(Box::new(PwCapture { source }))
    }
}

struct PwCapture {
    source: PwRecordSource,
}

impl CaptureSession for PwCapture {
    fn sample_rate(&self) -> u32 {
        wrone_foundation::contracts::AudioSource::sample_rate(&self.source)
    }

    fn control(&self) -> CaptureHandle {
        CaptureHandle::Process(self.source.capture_control())
    }

    fn read_chunk(&mut self) -> Result<AudioChunk> {
        wrone_foundation::contracts::AudioSource::read_chunk(&mut self.source)
    }
}

enum MockChunks {
    /// Emit these chunks, then EOF.
    Fixed(Vec<AudioChunk>),
    /// Emit the same chunk forever until stopped (daemon smoke tests).
    Endless(AudioChunk),
}

/// Deterministic capture for `wrone daemon --mock`.
pub struct MockCaptureBackend {
    chunks: MockChunks,
    interval: Duration,
}

impl MockCaptureBackend {
    pub fn fixed(chunks: Vec<AudioChunk>) -> Self {
        Self {
            chunks: MockChunks::Fixed(chunks),
            interval: Duration::ZERO,
        }
    }

    pub fn endless(chunk: AudioChunk, interval: Duration) -> Self {
        Self {
            chunks: MockChunks::Endless(chunk),
            interval,
        }
    }
}

impl CaptureBackend for MockCaptureBackend {
    fn open(&self) -> Result<Box<dyn CaptureSession>> {
        match &self.chunks {
            MockChunks::Fixed(chunks) => Ok(Box::new(MockCapture {
                chunks: MockChunks::Fixed(chunks.clone()),
                index: 0,
                stop: Arc::new(AtomicBool::new(false)),
                interval: self.interval,
            })),
            MockChunks::Endless(chunk) => Ok(Box::new(MockCapture {
                chunks: MockChunks::Endless(chunk.clone()),
                index: 0,
                stop: Arc::new(AtomicBool::new(false)),
                interval: self.interval,
            })),
        }
    }
}

struct MockCapture {
    chunks: MockChunks,
    index: usize,
    stop: Arc<AtomicBool>,
    interval: Duration,
}

impl CaptureSession for MockCapture {
    fn sample_rate(&self) -> u32 {
        match &self.chunks {
            MockChunks::Fixed(chunks) => chunks
                .first()
                .map(|chunk| chunk.sample_rate)
                .unwrap_or(16_000),
            MockChunks::Endless(chunk) => chunk.sample_rate,
        }
    }

    fn control(&self) -> CaptureHandle {
        CaptureHandle::Flag(Arc::clone(&self.stop))
    }

    fn read_chunk(&mut self) -> Result<AudioChunk> {
        if self.stop.load(Ordering::Acquire) {
            return Ok(AudioChunk::empty(self.sample_rate()));
        }
        match &self.chunks {
            MockChunks::Fixed(chunks) => {
                let chunk = chunks
                    .get(self.index)
                    .cloned()
                    .unwrap_or_else(|| AudioChunk::empty(self.sample_rate()));
                self.index += 1;
                Ok(chunk)
            }
            MockChunks::Endless(chunk) => {
                if !self.interval.is_zero() {
                    std::thread::sleep(self.interval);
                }
                Ok(chunk.clone())
            }
        }
    }
}

struct ActiveSession {
    id: u64,
    mode: DictationMode,
    stop: Arc<AtomicBool>,
    control: Option<CaptureHandle>,
    join: Option<std::thread::JoinHandle<()>>,
}

struct SessionCleanup {
    active: Arc<Mutex<Option<ActiveSession>>>,
    id: u64,
}

impl Drop for SessionCleanup {
    fn drop(&mut self) {
        let mut slot = self.active.lock();
        if slot.as_ref().is_some_and(|session| session.id == self.id) {
            *slot = None;
        }
    }
}

/// Bounded backlog between the capture pump and the commit loop. The pump
/// keeps reading while the previous sentence is rewritten and committed; a
/// full queue aborts the session with an explicit error instead of silently
/// dropping audio. At 20 ms per chunk this holds roughly 164 s.
const CONTINUOUS_BACKLOG_CHUNKS: usize = 8_192;

/// Explicit failure used when the bounded capture backlog overflows.
///
/// Kept as a function so the consumer can test both the steady-state and the
/// drain-race paths without constructing 8,192 chunks.
fn continuous_backlog_error(overflowed: bool) -> Option<WroneError> {
    overflowed.then(|| {
        WroneError::Audio(format!(
            "continuous audio backlog exceeded {CONTINUOUS_BACKLOG_CHUNKS} chunks; \
             session aborted instead of dropping audio"
        ))
    })
}

/// Drives one dictation at a time: capture thread, VAD endpointing, streaming
/// ASR, second pass and the LLM commit.
pub struct DictationDriver {
    pipeline: Arc<Pipeline>,
    backend: Arc<dyn CaptureBackend>,
    runtime: tokio::runtime::Handle,
    /// `audio.vad_enabled` is restart-required; whether VAD runs is fixed at
    /// construction.
    vad_enabled: bool,
    max_seconds: f32,
    next_id: AtomicU64,
    active: Arc<Mutex<Option<ActiveSession>>>,
}

impl DictationDriver {
    pub fn new(
        pipeline: Arc<Pipeline>,
        backend: Arc<dyn CaptureBackend>,
        runtime: tokio::runtime::Handle,
        config: &WroneConfig,
    ) -> Self {
        Self {
            pipeline,
            backend,
            runtime,
            vad_enabled: config.audio.vad_enabled,
            max_seconds: config.audio.max_recording_seconds.max(1) as f32,
            next_id: AtomicU64::new(0),
            active: Arc::new(Mutex::new(None)),
        }
    }

    /// VAD options for the next session. The endpoint-silence threshold is
    /// hot-applied (`asr.endpoint_silence_ms`, ADR-015); the recording cap and
    /// VAD enable flag remain restart-required.
    fn vad_options(&self) -> Option<VadOptions> {
        let endpoint_silence_ms = self.pipeline.config().asr.endpoint_silence_ms.max(1);
        self.vad_enabled.then(|| VadOptions {
            endpoint_silence_ms,
            max_seconds: self.max_seconds,
            ..VadOptions::default()
        })
    }

    pub fn pipeline(&self) -> &Arc<Pipeline> {
        &self.pipeline
    }

    fn start_impl(&self, mode: DictationMode, raw: bool) -> Result<()> {
        if raw && mode != DictationMode::Single {
            return Err(WroneError::Unsupported(
                "raw dictation is only available in single-shot mode".into(),
            ));
        }
        let id = self.next_id.fetch_add(1, Ordering::AcqRel) + 1;
        let stop = Arc::new(AtomicBool::new(false));
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<CaptureHandle>>(1);

        // Single-shot always forces VAD: the first endpoint is the end of the
        // request. The user can still stop earlier from the floating bar.
        let vad = if mode == DictationMode::Single {
            Some(VadOptions {
                endpoint_silence_ms: self.pipeline.config().asr.endpoint_silence_ms.max(1),
                max_seconds: self.max_seconds,
                ..VadOptions::default()
            })
        } else {
            self.vad_options()
        };

        let worker = AudioWorker {
            pipeline: Arc::clone(&self.pipeline),
            backend: Arc::clone(&self.backend),
            runtime: self.runtime.clone(),
            vad,
            max_seconds: self.max_seconds,
            mode,
            raw,
            id,
            stop: Arc::clone(&stop),
            active: Arc::clone(&self.active),
        };

        // Check and reserve the slot while holding the mutex so two
        // `StartDictation` calls cannot both spawn a worker.
        let mut finished = None;
        {
            let mut slot = self.active.lock();
            if let Some(session) = slot.as_ref() {
                // W-038: after a commit the pipeline is Idle as soon as the
                // Idle event is broadcast, but the audio worker clears this
                // slot only when it returns. A continuous re-arm can arrive
                // inside that window. A session that has already reported
                // ready (`control` is set) and left the pipeline Idle cannot
                // produce more audio, so reclaim it instead of reporting
                // Busy. A session that is still starting has no control yet
                // and must stay protected.
                if session.control.is_none() || self.pipeline.state() != PipelineState::Idle {
                    return Err(WroneError::Busy(
                        "another dictation session is still active".into(),
                    ));
                }
                finished = slot.take();
            }
            let join = std::thread::Builder::new()
                .name(format!("wrone-audio-{id}"))
                .spawn(move || worker.run(ready_tx))
                .map_err(|err| WroneError::Audio(format!("cannot spawn audio worker: {err}")))?;
            *slot = Some(ActiveSession {
                id,
                mode,
                stop: Arc::clone(&stop),
                control: None,
                join: Some(join),
            });
        }
        if let Some(previous) = finished {
            // The worker is past the commit; ask it to stop and detach. Its
            // cleanup is id-guarded, so it cannot clear the new session.
            previous.stop.store(true, Ordering::Release);
            if let Some(control) = &previous.control {
                control.request_stop();
            }
        }

        match ready_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(control)) => {
                let mut slot = self.active.lock();
                if let Some(session) = slot.as_mut().filter(|session| session.id == id) {
                    if session.stop.load(Ordering::Acquire) {
                        control.request_stop();
                    }
                    session.control = Some(control);
                }
                Ok(())
            }
            Ok(Err(err)) => {
                self.reap(id);
                Err(err)
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                self.stop_session(id);
                Err(WroneError::Timeout(
                    "timed out starting audio capture".into(),
                ))
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                self.reap(id);
                Err(WroneError::Audio(
                    "audio worker exited during startup".into(),
                ))
            }
        }
    }

    /// Wait for a specific session's worker (used by the startup error path).
    fn reap(&self, id: u64) {
        let join = {
            let mut slot = self.active.lock();
            match slot.as_ref() {
                Some(session) if session.id == id => slot.take().and_then(|session| session.join),
                _ => None,
            }
        };
        if let Some(join) = join {
            let _ = join.join();
        }
    }

    fn stop_session(&self, id: u64) {
        let control = {
            let mut slot = self.active.lock();
            match slot.as_mut() {
                Some(session) if session.id == id => {
                    session.stop.store(true, Ordering::Release);
                    session.control.clone()
                }
                _ => None,
            }
        };
        if let Some(control) = control {
            control.request_stop();
        }
    }

    /// Stop capture and join the worker within `timeout`. Used by shutdown.
    pub fn shutdown(&self) {
        let session = self.active.lock().take();
        let Some(session) = session else {
            return;
        };
        session.stop.store(true, Ordering::Release);
        if let Some(control) = &session.control {
            control.request_stop();
        }
        // Cancelling releases the state machine and makes a rewrite in flight
        // return immediately instead of waiting for the full LLM timeout.
        let _ = self.pipeline.cancel();

        if let Some(join) = session.join {
            let deadline = Instant::now() + Duration::from_secs(2);
            while !join.is_finished() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            if join.is_finished() {
                let _ = join.join();
            }
        }
    }
}

impl DictationOperations for DictationDriver {
    fn start_dictation(&self, mode: DictationMode, raw: bool) -> Result<()> {
        self.start_impl(mode, raw)
    }

    fn stop_dictation(&self) -> Result<()> {
        let control = {
            let mut slot = self.active.lock();
            let session = slot
                .as_mut()
                .ok_or_else(|| WroneError::Busy("no dictation is currently recording".into()))?;
            session.stop.store(true, Ordering::Release);
            match self.pipeline.state() {
                // A continuous session stays `Listening` until the worker has
                // drained the queued audio and committed the last sentence.
                // Queue overflow and capture errors are handled there.
                PipelineState::Listening if session.mode == DictationMode::Continuous => {}
                PipelineState::Listening => {
                    // Move to Finalizing before killing the child so the audio
                    // worker never mistakes the EOF for a cancelled session.
                    self.pipeline.finish_listening()?;
                }
                PipelineState::Finalizing
                | PipelineState::Rewriting
                | PipelineState::Committing => {}
                other => {
                    return Err(WroneError::Busy(format!(
                        "cannot stop dictation while {other:?}"
                    )));
                }
            }
            session.control.clone()
        };
        if let Some(control) = control {
            control.request_stop();
        }
        Ok(())
    }

    fn cancel(&self) -> Result<()> {
        let control = {
            let mut slot = self.active.lock();
            slot.as_mut().map(|session| {
                session.stop.store(true, Ordering::Release);
                session.control.clone()
            })
        };
        if let Some(control) = control.flatten() {
            control.request_stop();
        }
        self.pipeline.cancel()
    }

    fn toggle_dictation(&self) -> Result<()> {
        match self.pipeline.state() {
            PipelineState::Listening | PipelineState::Finalizing => self.stop_dictation(),
            _ => self.start_dictation(DictationMode::Toggle, false),
        }
    }

    fn stop_speaking(&self) -> Result<()> {
        self.pipeline.stop_speaking()
    }

    fn report_error(&self, message: &str) {
        self.pipeline.report_error(message);
    }

    fn state(&self) -> PipelineState {
        self.pipeline.state()
    }
}

struct AudioWorker {
    pipeline: Arc<Pipeline>,
    backend: Arc<dyn CaptureBackend>,
    runtime: tokio::runtime::Handle,
    vad: Option<VadOptions>,
    max_seconds: f32,
    mode: DictationMode,
    raw: bool,
    id: u64,
    stop: Arc<AtomicBool>,
    active: Arc<Mutex<Option<ActiveSession>>>,
}

impl AudioWorker {
    fn run(self, ready: mpsc::SyncSender<Result<CaptureHandle>>) {
        if self.mode == DictationMode::Continuous {
            self.run_continuous(ready);
        } else {
            self.run_single(ready);
        }
    }

    fn run_single(self, ready: mpsc::SyncSender<Result<CaptureHandle>>) {
        let _cleanup = SessionCleanup {
            active: Arc::clone(&self.active),
            id: self.id,
        };
        let mut capture = match self.backend.open() {
            Ok(capture) => capture,
            Err(err) => {
                let _ = ready.send(Err(err));
                return;
            }
        };
        let control = capture.control();
        let sample_rate = capture.sample_rate();
        let mut stream = match self.pipeline.begin_stream(sample_rate) {
            Ok(stream) => stream,
            Err(err) => {
                let _ = ready.send(Err(err));
                return;
            }
        };

        if ready.send(Ok(control)).is_err() {
            // The starter gave up: never leave the pipeline listening.
            self.pipeline.cancel().ok();
            return;
        }

        let mut detector = match self
            .vad
            .clone()
            .map(|options| SpeechDetector::new(options, sample_rate))
            .transpose()
        {
            Ok(detector) => detector,
            Err(err) => {
                self.pipeline.fail_dictation(err);
                return;
            }
        };
        let max_ms = (self.max_seconds * 1_000.0) as u64;
        let mut no_speech = false;

        loop {
            if self.stop.load(Ordering::Acquire) {
                break;
            }
            let chunk = match capture.read_chunk() {
                Ok(chunk) => chunk,
                Err(err) => {
                    if self.stop.load(Ordering::Acquire) {
                        break;
                    }
                    self.pipeline.fail_dictation(err);
                    return;
                }
            };
            if chunk.is_empty() {
                break;
            }
            if let Err(err) = self.pipeline.accept_stream(&mut stream, &chunk) {
                if matches!(err, WroneError::Cancelled(_)) {
                    return;
                }
                self.pipeline.fail_dictation(err);
                return;
            }
            if let Some(detector) = detector.as_mut() {
                let detection = detector.push(&chunk);
                if detection.ended {
                    no_speech = detector.end_reason() == Some(EndReason::MaxDuration)
                        && !detector.has_speech();
                    break;
                }
            }
            if stream.recorded_ms() >= max_ms {
                no_speech = detector
                    .as_ref()
                    .is_some_and(|detector| !detector.has_speech());
                break;
            }
        }

        if no_speech {
            self.pipeline.fail_dictation(WroneError::Audio(format!(
                "no speech detected within {max_ms} ms"
            )));
            return;
        }
        // A cancel moves the pipeline to Idle; there is nothing to commit.
        if self.pipeline.state() == PipelineState::Idle {
            return;
        }
        // A tap shorter than one audio chunk has no utterance to decode. End
        // cleanly instead of asking the ASR to finalize zero samples.
        if stream.recorded_samples() == 0 {
            self.pipeline.cancel().ok();
            return;
        }

        match self.pipeline.finish_stream(stream) {
            Ok(outcome) => {
                let result = if self.raw {
                    self.runtime
                        .block_on(self.pipeline.process_transcript_raw(outcome.transcript))
                } else {
                    self.runtime
                        .block_on(self.pipeline.process_transcript(outcome.transcript))
                };
                if let Err(err) = result {
                    warn!(error = %err, "dictation commit failed");
                }
            }
            Err(WroneError::Cancelled(_)) => {}
            Err(err) => self.pipeline.fail_dictation(err),
        }
    }

    /// Continuous dictation: one capture stream, VAD sentence segmentation,
    /// and one ASR/rewrite/commit per detected sentence.
    ///
    /// A pump thread keeps reading while the previous sentence is being
    /// rewritten, so the microphone is never paused during a commit. The
    /// bounded queue turns overflow into an explicit error instead of silent
    /// audio loss.
    fn run_continuous(self, ready: mpsc::SyncSender<Result<CaptureHandle>>) {
        enum ContinuousEvent {
            Chunk(AudioChunk),
            Ended,
            Failed(WroneError),
        }

        let _cleanup = SessionCleanup {
            active: Arc::clone(&self.active),
            id: self.id,
        };
        let mut capture = match self.backend.open() {
            Ok(capture) => capture,
            Err(err) => {
                let _ = ready.send(Err(err));
                return;
            }
        };
        let control = capture.control();
        let sample_rate = capture.sample_rate();
        if let Err(err) = self.pipeline.begin_dictation() {
            let _ = ready.send(Err(err));
            return;
        }
        if ready.send(Ok(control.clone())).is_err() {
            self.pipeline.cancel().ok();
            return;
        }

        // Continuous mode forces VAD even when `audio.vad_enabled` is false:
        // sentence boundaries are the whole point of the mode.
        let endpoint_silence_ms = self.pipeline.config().asr.endpoint_silence_ms.max(1);
        let options = VadOptions {
            endpoint_silence_ms,
            max_seconds: self.max_seconds,
            ..VadOptions::default()
        };
        let mut detector = match SpeechDetector::new(options.clone(), sample_rate) {
            Ok(detector) => Some(detector),
            Err(err) => {
                self.pipeline.fail_dictation(err);
                control.request_stop();
                return;
            }
        };

        let (tx, rx) = mpsc::sync_channel::<ContinuousEvent>(CONTINUOUS_BACKLOG_CHUNKS);
        let overflow = Arc::new(AtomicBool::new(false));
        let pump_stop = Arc::clone(&self.stop);
        let pump_overflow = Arc::clone(&overflow);
        let pump = std::thread::Builder::new()
            .name(format!("wrone-capture-{}", self.id))
            .spawn(move || {
                loop {
                    if pump_stop.load(Ordering::Acquire) {
                        let _ = tx.send(ContinuousEvent::Ended);
                        return;
                    }
                    let chunk = match capture.read_chunk() {
                        Ok(chunk) if chunk.is_empty() => {
                            let _ = tx.send(ContinuousEvent::Ended);
                            return;
                        }
                        Ok(chunk) => chunk,
                        Err(err) => {
                            if pump_stop.load(Ordering::Acquire) {
                                let _ = tx.send(ContinuousEvent::Ended);
                            } else {
                                let _ = tx.send(ContinuousEvent::Failed(err));
                            }
                            return;
                        }
                    };
                    match tx.try_send(ContinuousEvent::Chunk(chunk)) {
                        Ok(()) => {}
                        Err(mpsc::TrySendError::Full(_)) => {
                            pump_overflow.store(true, Ordering::Release);
                            return;
                        }
                        Err(mpsc::TrySendError::Disconnected(_)) => return,
                    }
                }
            });
        let pump = match pump {
            Ok(pump) => pump,
            Err(err) => {
                self.pipeline.fail_dictation(WroneError::Audio(format!(
                    "cannot spawn continuous capture pump: {err}"
                )));
                control.request_stop();
                return;
            }
        };

        let pre_roll_chunks = (options.pre_roll_ms / options.frame_ms.max(1)) as usize;
        let mut pre_roll: VecDeque<AudioChunk> = VecDeque::with_capacity(pre_roll_chunks + 1);
        let mut stream = None;
        let mut failure = None;
        let mut aborted = false;

        while let Ok(event) = rx.recv() {
            if let Some(err) = continuous_backlog_error(overflow.load(Ordering::Acquire)) {
                failure = Some(err);
                break;
            }
            // Cancel/focus loss can return the pipeline to Idle while the
            // pump still has queued audio. That is a clean cancellation, not
            // a capture failure, and must not notify the user.
            if self.pipeline.state() == PipelineState::Idle {
                aborted = true;
                break;
            }
            match event {
                ContinuousEvent::Ended => break,
                ContinuousEvent::Failed(err) => {
                    failure = Some(err);
                    break;
                }
                ContinuousEvent::Chunk(chunk) => {
                    let mut rest = chunk;
                    loop {
                        if rest.is_empty() {
                            break;
                        }
                        let detection = match detector.as_mut() {
                            Some(detector) => detector.push(&rest),
                            None => break,
                        };
                        let split = detection.consumed.min(rest.samples.len());
                        if split == 0 {
                            failure = Some(WroneError::Audio(
                                "continuous detector rejected the audio chunk".into(),
                            ));
                            break;
                        }
                        if detection.started && stream.is_none() {
                            match self.pipeline.begin_stream_in_session(sample_rate) {
                                Ok(mut fresh) => {
                                    for old in pre_roll.drain(..) {
                                        if let Err(err) =
                                            self.pipeline.accept_stream(&mut fresh, &old)
                                        {
                                            if self.pipeline.state() == PipelineState::Idle {
                                                aborted = true;
                                            } else {
                                                failure = Some(err);
                                            }
                                            break;
                                        }
                                    }
                                    if failure.is_none() && !aborted {
                                        stream = Some(fresh);
                                    }
                                }
                                Err(err) => {
                                    if self.pipeline.state() == PipelineState::Idle {
                                        aborted = true;
                                        break;
                                    }
                                    failure = Some(err);
                                    break;
                                }
                            }
                        }
                        if failure.is_some() || aborted {
                            break;
                        }

                        // Split at the VAD endpoint so samples that belong to
                        // the next sentence are not dropped or decoded into
                        // the sentence that just ended.
                        let head = (split < rest.samples.len())
                            .then(|| {
                                AudioChunk::new(rest.sample_rate, rest.samples[..split].to_vec())
                            })
                            .transpose();
                        let tail = (split < rest.samples.len())
                            .then(|| {
                                AudioChunk::new(rest.sample_rate, rest.samples[split..].to_vec())
                            })
                            .transpose();
                        let (head, tail) = match (head, tail) {
                            (Ok(head), Ok(tail)) => (head, tail),
                            (Err(err), _) | (_, Err(err)) => {
                                failure = Some(err);
                                break;
                            }
                        };

                        if let Some(active) = stream.as_mut() {
                            let part = head.as_ref().unwrap_or(&rest);
                            if let Err(err) = self.pipeline.accept_stream(active, part) {
                                if self.pipeline.state() == PipelineState::Idle {
                                    aborted = true;
                                } else {
                                    failure = Some(err);
                                }
                                break;
                            }
                        } else if !detection.ended && pre_roll_chunks > 0 {
                            pre_roll.push_back(head.unwrap_or(rest));
                            while pre_roll.len() > pre_roll_chunks {
                                pre_roll.pop_front();
                            }
                        }

                        if !detection.ended {
                            break;
                        }
                        let speech = detector.take().and_then(SpeechDetector::finish);
                        if let Some(active) = stream.take() {
                            if speech.is_none() {
                                // Max-duration end without speech: no commit.
                                drop(active);
                            } else if !self.commit_continuous_sentence(active) {
                                aborted = true;
                                break;
                            }
                        } else if speech.is_some() {
                            failure = Some(WroneError::Audio(
                                "continuous sentence ended before its ASR session started".into(),
                            ));
                            break;
                        }
                        pre_roll.clear();
                        detector = match SpeechDetector::new(options.clone(), sample_rate) {
                            Ok(detector) => Some(detector),
                            Err(err) => {
                                failure = Some(err);
                                break;
                            }
                        };
                        match tail {
                            Some(tail) => rest = tail,
                            None => break,
                        }
                    }
                    if failure.is_some() || aborted {
                        break;
                    }
                }
            }
        }

        drop(rx);
        control.request_stop();
        let _ = pump.join();

        // The pump sets the flag after its last successful enqueue. If the
        // consumer drained the queue at the same moment, the loop can exit
        // without observing the flag; re-check after the join so overflow is
        // never mistaken for a clean stop.
        if failure.is_none() {
            failure = continuous_backlog_error(overflow.load(Ordering::Acquire));
        }
        if let Some(err) = failure {
            self.pipeline.fail_dictation(err);
            return;
        }
        if aborted {
            return;
        }
        if self.pipeline.state() != PipelineState::Idle {
            // Flush the sentence that was still in progress when the user
            // stopped. `finish()` trims the trailing silence.
            let speech = detector.take().and_then(SpeechDetector::finish);
            if let Some(active) = stream.take()
                && speech.is_some()
                && !self.commit_continuous_sentence(active)
            {
                return;
            }
            if let Err(err) = self.pipeline.end_continuous() {
                warn!(error = %err, "continuous session did not end cleanly");
            }
        }
    }

    fn commit_continuous_sentence(&self, session: crate::pipeline::StreamingSession) -> bool {
        match self.pipeline.finish_stream_continuous(session) {
            Ok(outcome) => match self.runtime.block_on(
                self.pipeline
                    .process_transcript_continuous(outcome.transcript),
            ) {
                Ok(_) => true,
                Err(WroneError::Cancelled(_)) => false,
                Err(err) => {
                    warn!(error = %err, "continuous sentence commit failed");
                    // Transition failures can leave the pipeline in
                    // Finalizing/Rewriting; make sure the worker exits through
                    // the normal error path instead of leaving the daemon
                    // stuck. A cancellation already returned to Idle.
                    if self.pipeline.state() != PipelineState::Idle {
                        self.pipeline.fail_dictation(err);
                    }
                    false
                }
            },
            Err(WroneError::Cancelled(_)) => false,
            Err(err) => {
                self.pipeline.fail_dictation(err);
                false
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Assembly
// ---------------------------------------------------------------------------

/// One background warmup executed after the IPC socket is available.
pub struct WarmupTask {
    pub name: &'static str,
    pub run: Box<dyn FnOnce() -> Result<u128> + Send + 'static>,
}

/// Owns subprocesses that must outlive the pipeline (llama-server).
pub struct RuntimeResources {
    #[cfg(feature = "llama")]
    llama_server: Option<wrone_llm::LlamaServer>,
}

impl RuntimeResources {
    fn empty() -> Self {
        Self {
            #[cfg(feature = "llama")]
            llama_server: None,
        }
    }
}

/// Everything the daemon process owns. `resources` must be dropped after the
/// pipeline stops using the engines.
pub struct DaemonApp {
    pub pipeline: Arc<Pipeline>,
    pub backend: Arc<dyn CaptureBackend>,
    pub config: WroneConfig,
    pub models: Vec<wrone_foundation::models::ModelProfile>,
    pub notices: Vec<String>,
    pub warmups: Vec<WarmupTask>,
    pub resources: RuntimeResources,
}

pub fn assemble(paths: &WronePaths, config: WroneConfig, mock: bool) -> Result<DaemonApp> {
    config.validate()?;
    if mock {
        return assemble_mock(config);
    }
    #[cfg(all(feature = "sherpa", feature = "llama"))]
    {
        assemble_real(paths, config)
    }
    #[cfg(not(all(feature = "sherpa", feature = "llama")))]
    {
        let _ = paths;
        Err(WroneError::Config(
            "the real daemon requires a build with --features sherpa,llama; \
             pass --mock for the deterministic mock pipeline"
                .into(),
        ))
    }
}

/// Deterministic pipeline used by `wrone daemon --mock` and the daemon gate.
pub fn assemble_mock(config: WroneConfig) -> Result<DaemonApp> {
    use crate::pipeline::{PipelineDeps, TtsBuild};
    use wrone_asr::mock::MockAsr;
    use wrone_audio::NullSink;
    use wrone_llm::mock::MockRewriter;
    use wrone_tts::mock::MockTts;

    let pipeline = Arc::new(Pipeline::new(
        config.clone(),
        PipelineDeps {
            asr: Arc::new(MockAsr::new("你好世界", "你好")),
            rewriter: Arc::new(MockRewriter::success("你好，世界。")),
            tts: Arc::new(MockTts::new()),
            sink: Arc::new(NullSink),
            finalizer: None,
            tts_factory: Some(Arc::new(|_config: &WroneConfig| {
                Ok(TtsBuild {
                    engine: Arc::new(MockTts::new()),
                    notices: Vec::new(),
                })
            })),
        },
    ));
    let sample_rate = config.audio.sample_rate;
    let chunk = AudioChunk::new(sample_rate, vec![0.0; (sample_rate as usize / 50).max(1)])?;
    Ok(DaemonApp {
        pipeline,
        backend: Arc::new(MockCaptureBackend::endless(
            chunk,
            Duration::from_millis(20),
        )),
        config,
        models: Vec::new(),
        notices: Vec::new(),
        warmups: Vec::new(),
        resources: RuntimeResources::empty(),
    })
}

#[cfg(all(feature = "sherpa", feature = "llama"))]
pub fn assemble_real(paths: &WronePaths, config: WroneConfig) -> Result<DaemonApp> {
    use wrone_asr::model::{OfflineModelPaths, StreamingModelPaths};
    use wrone_asr::sensevoice::SenseVoiceFinalizer;
    use wrone_asr::sherpa::{SherpaStreamingAsr, StreamingOptions};
    use wrone_audio::PwPlaySink;
    use wrone_foundation::contracts::{
        AsrFinalizer, AsrQuality, Language, RewriteRequest, TtsQuality,
    };
    use wrone_llm::{LlamaRewriter, LlamaServer, LlamaServerConfig, TextRewriter};
    use wrone_tts::quality::{HqPreflightReport, QualityTts};

    use crate::pipeline::{PipelineDeps, TtsBuild, TtsFactory};

    let models_root = std::env::var_os("WRONE_MODELS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| paths.models_dir());

    // --- ASR -------------------------------------------------------------
    let asr_dir = resolve_model_dir(
        "WRONE_ASR_MODEL_DIR",
        config.asr.model_dir.as_deref(),
        &models_root,
        &[
            "asr-streaming-zipformer-bilingual-zh-en",
            "asr/streaming-zipformer-bilingual-zh-en-2023-02-20",
            "asr/streaming-zipformer-bilingual-zh-en",
        ],
    )?;
    let streaming_paths = StreamingModelPaths::from_dir(&asr_dir)?;
    let asr = Arc::new(SherpaStreamingAsr::new(
        &streaming_paths,
        StreamingOptions {
            num_threads: i32::from(config.asr.num_threads.max(1)),
            ..StreamingOptions::default()
        },
    )?);

    let finalizer: Option<Arc<dyn AsrFinalizer>> = if config.asr.quality == AsrQuality::Fast {
        None
    } else {
        let final_dir = resolve_model_dir(
            "WRONE_ASR_FINAL_DIR",
            None,
            &models_root,
            &[
                "asr-sensevoice-small-int8",
                "asr/sensevoice",
                "asr/sensevoice-small",
            ],
        )?;
        let offline_paths = OfflineModelPaths::from_dir(&final_dir)?;
        Some(Arc::new(SenseVoiceFinalizer::new(
            &offline_paths,
            i32::from(config.asr.num_threads.max(1)),
        )?))
    };

    // --- TTS -------------------------------------------------------------
    let mut warmups = Vec::new();
    let mut notices = Vec::new();
    let mut tts_factory: Option<TtsFactory> = None;
    let tts: Arc<dyn TtsEngine> = if !config.tts.enabled {
        Arc::new(wrone_tts::mock::MockTts::new())
    } else {
        let tts_dir = resolve_model_dir(
            "WRONE_TTS_MODEL_DIR",
            config.tts.model_dir.as_deref(),
            &models_root,
            &[
                "tts-kokoro-multi-lang-v1-1-fp32",
                "tts/kokoro-multi-lang-v1_1",
                "tts/kokoro-multi-lang-v1_0",
            ],
        )?;
        let kokoro_paths = KokoroModelPaths::from_model_dir(&tts_dir)?;
        let cache_root = paths.tts_cache_dir();
        let cache_enabled = config.tts.cache_enabled;

        let hq_requested = matches!(config.tts.quality, TtsQuality::High | TtsQuality::Auto);
        let mut hq_config = None;
        let report = if hq_requested {
            let hq = HqConfig::from_env()?;
            let report = hq.preflight();
            hq_config = Some(hq);
            report
        } else {
            HqPreflightReport::new(Vec::new(), 0, 0)
        };

        let mut balanced_handle: Option<Arc<BalancedEngine>> = None;
        let mut high_handle: Option<Arc<HighEngine>> = None;
        let quality = QualityTts::select(
            config.tts.quality,
            &report,
            || {
                let engine = Arc::new(BalancedEngine::load(
                    kokoro_paths.clone(),
                    cache_root.join("kokoro"),
                    cache_enabled,
                )?);
                balanced_handle = Some(Arc::clone(&engine));
                Ok(engine)
            },
            || {
                let hq = hq_config.clone().ok_or_else(|| {
                    WroneError::Config("internal error: HQ tier selected without HQ config".into())
                })?;
                let engine = Arc::new(HighEngine::load(
                    hq,
                    cache_root.join("qwen3-tts"),
                    cache_enabled,
                ));
                high_handle = Some(Arc::clone(&engine));
                Ok(engine)
            },
        )?;

        if let Some(notice) = quality.decision().notice() {
            warn!(%notice, "TTS quality downgraded");
            notices.push(notice);
        }
        if let Some(engine) = balanced_handle {
            warmups.push(WarmupTask {
                name: "kokoro-tts",
                run: Box::new(move || engine.warmup()),
            });
        }
        let _ = high_handle;

        // Hot `tts.quality` rebuild (ADR-015). The factory performs the same
        // preflight/selection as startup and never silently falls back: high
        // without a ready HQ backend returns an error and the update is
        // rejected; auto downgrades are returned as visible notices (F-13).
        let factory_kokoro = kokoro_paths.clone();
        let factory_cache = cache_root.clone();
        tts_factory = Some(Arc::new(move |desired: &WroneConfig| {
            let hq_requested = matches!(desired.tts.quality, TtsQuality::High | TtsQuality::Auto);
            let mut hq_config = None;
            let report = if hq_requested {
                let hq = HqConfig::from_env()?;
                let report = hq.preflight();
                hq_config = Some(hq);
                report
            } else {
                HqPreflightReport::new(Vec::new(), 0, 0)
            };
            let quality = QualityTts::select(
                desired.tts.quality,
                &report,
                || {
                    Ok(BalancedEngine::load(
                        factory_kokoro.clone(),
                        factory_cache.join("kokoro"),
                        cache_enabled,
                    )?)
                },
                || {
                    let hq = hq_config.clone().ok_or_else(|| {
                        WroneError::Config(
                            "internal error: HQ tier selected without HQ config".into(),
                        )
                    })?;
                    Ok(HighEngine::load(
                        hq,
                        factory_cache.join("qwen3-tts"),
                        cache_enabled,
                    ))
                },
            )?;
            let notices: Vec<String> = quality.decision().notice().into_iter().collect();
            for notice in &notices {
                warn!(%notice, "TTS quality downgraded after config update");
            }
            let engine: Arc<dyn TtsEngine> = Arc::new(quality);
            Ok(TtsBuild { engine, notices })
        }));

        Arc::new(quality)
    };

    // --- LLM -------------------------------------------------------------
    let mut resources = RuntimeResources::empty();
    let (rewriter, llm_warmup): (Arc<dyn TextRewriter>, Option<WarmupTask>) = if config.llm.enabled
    {
        let server_config = LlamaServerConfig::from_app_config(&config.llm)?;
        let server = LlamaServer::start(server_config)?;
        let rewriter = Arc::new(LlamaRewriter::from_server(
            &server,
            Duration::from_millis(config.llm.timeout_ms),
            config.llm.max_tokens,
        )?);
        resources.llama_server = Some(server);
        let warm = Arc::clone(&rewriter);
        (
            rewriter,
            Some(WarmupTask {
                name: "llm",
                run: Box::new(move || {
                    let runtime = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .map_err(|err| {
                            WroneError::Other(format!("cannot build warmup runtime: {err}"))
                        })?;
                    let started = Instant::now();
                    let request = RewriteRequest {
                        text: "你好".to_string(),
                        language: Language::Auto,
                    };
                    // The timeout future needs the runtime context, so
                    // build it inside `block_on` rather than before.
                    match runtime.block_on(async move {
                        tokio::time::timeout(Duration::from_secs(30), warm.rewrite(request)).await
                    }) {
                        Ok(Ok(_)) => Ok(started.elapsed().as_millis()),
                        Ok(Err(err)) => Err(err),
                        Err(_) => Err(WroneError::Timeout(
                            "llm warmup exceeded the 30 s budget".into(),
                        )),
                    }
                }),
            }),
        )
    } else {
        (
            Arc::new(wrone_llm::mock::MockRewriter::failure("llm disabled")),
            None,
        )
    };
    warmups.extend(llm_warmup);

    let pipeline = Arc::new(Pipeline::new(
        config.clone(),
        PipelineDeps {
            asr,
            rewriter,
            tts,
            sink: Arc::new(PwPlaySink::new()),
            finalizer,
            tts_factory,
        },
    ));

    Ok(DaemonApp {
        pipeline,
        backend: Arc::new(PwRecordBackend {
            program: config.audio.capture_command.clone(),
            device: config.audio.device.clone(),
            sample_rate: config.audio.sample_rate,
        }),
        config,
        models: Vec::new(),
        notices,
        warmups,
        resources,
    })
}

#[cfg(all(feature = "sherpa", feature = "llama"))]
enum BalancedEngine {
    Plain(SherpaKokoroTts),
    Cached(CachedTts<SherpaKokoroTts>),
}

#[cfg(all(feature = "sherpa", feature = "llama"))]
impl BalancedEngine {
    fn load(
        paths: wrone_tts::sherpa::KokoroModelPaths,
        cache_dir: PathBuf,
        cache_enabled: bool,
    ) -> Result<Self> {
        let engine = SherpaKokoroTts::new(paths)?;
        Ok(if cache_enabled {
            Self::Cached(CachedTts::new(engine, TtsCache::new(cache_dir)))
        } else {
            Self::Plain(engine)
        })
    }

    fn warmup(&self) -> Result<u128> {
        match self {
            Self::Plain(engine) => engine.warmup(),
            Self::Cached(engine) => engine.inner().warmup(),
        }
    }
}

#[cfg(all(feature = "sherpa", feature = "llama"))]
enum HighEngine {
    Plain(LlamaTtsEngine),
    Cached(CachedTts<LlamaTtsEngine>),
}

#[cfg(all(feature = "sherpa", feature = "llama"))]
impl HighEngine {
    fn load(config: HqConfig, cache_dir: PathBuf, cache_enabled: bool) -> Self {
        let engine = LlamaTtsEngine::new(config);
        if cache_enabled {
            Self::Cached(CachedTts::new(engine, TtsCache::new(cache_dir)))
        } else {
            Self::Plain(engine)
        }
    }
}

#[cfg(all(feature = "sherpa", feature = "llama"))]
impl wrone_tts::TtsEngine for BalancedEngine {
    fn name(&self) -> &str {
        match self {
            Self::Plain(engine) => engine.name(),
            Self::Cached(engine) => TtsEngine::name(engine),
        }
    }

    fn sample_rate(&self) -> u32 {
        match self {
            Self::Plain(engine) => engine.sample_rate(),
            Self::Cached(engine) => TtsEngine::sample_rate(engine),
        }
    }

    fn synthesize(
        &self,
        request: &wrone_foundation::contracts::TtsRequest,
    ) -> Result<wrone_foundation::contracts::AudioBuffer> {
        match self {
            Self::Plain(engine) => engine.synthesize(request),
            Self::Cached(engine) => engine.synthesize(request),
        }
    }
}

#[cfg(all(feature = "sherpa", feature = "llama"))]
impl wrone_tts::TtsEngine for HighEngine {
    fn name(&self) -> &str {
        match self {
            Self::Plain(engine) => engine.name(),
            Self::Cached(engine) => TtsEngine::name(engine),
        }
    }

    fn sample_rate(&self) -> u32 {
        match self {
            Self::Plain(engine) => engine.sample_rate(),
            Self::Cached(engine) => TtsEngine::sample_rate(engine),
        }
    }

    fn synthesize(
        &self,
        request: &wrone_foundation::contracts::TtsRequest,
    ) -> Result<wrone_foundation::contracts::AudioBuffer> {
        match self {
            Self::Plain(engine) => engine.synthesize(request),
            Self::Cached(engine) => engine.synthesize(request),
        }
    }
}

#[cfg(all(feature = "sherpa", feature = "llama"))]
fn resolve_model_dir(
    env_key: &str,
    configured: Option<&Path>,
    models_root: &Path,
    candidates: &[&str],
) -> Result<PathBuf> {
    if let Some(value) = std::env::var_os(env_key) {
        let path = PathBuf::from(value);
        if path.is_dir() {
            return Ok(path);
        }
        return Err(WroneError::ModelMissing(format!(
            "{env_key}={} is not a directory",
            path.display()
        )));
    }
    if let Some(path) = configured {
        if path.is_dir() {
            return Ok(path.to_path_buf());
        }
        return Err(WroneError::ModelMissing(path.display().to_string()));
    }
    let mut tried = Vec::new();
    for candidate in candidates {
        let path = models_root.join(candidate);
        if path.is_dir() {
            return Ok(path);
        }
        tried.push(path.display().to_string());
    }
    Err(WroneError::ModelMissing(format!(
        "no model directory found (looked at {}); set {env_key} or the matching config path",
        tried.join(", ")
    )))
}

// ---------------------------------------------------------------------------
// Process lifecycle
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct DaemonOptions {
    /// Use the deterministic mock pipeline (explicit opt-in only, F-02).
    pub mock: bool,
    /// File that receives a successful `SetConfig` (ADR-015). The CLI passes
    /// `--config` here so the daemon never persists to a different file than
    /// the one it loaded.
    pub config_path: PathBuf,
}

/// Run the daemon until SIGTERM/SIGINT. Writes and removes its pid file.
pub fn run_daemon(paths: WronePaths, config: WroneConfig, options: DaemonOptions) -> Result<()> {
    tracing::debug!(mock = options.mock, "daemon starting");
    paths.ensure()?;
    let app = assemble(&paths, config, options.mock)?;
    let pid = PidFile::create(paths.runtime_dir.join("daemon.pid"))?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let result = runtime.block_on(run_async(app, paths.clone(), options.config_path));
    drop(pid);
    result
}

async fn run_async(app: DaemonApp, paths: WronePaths, config_path: PathBuf) -> Result<()> {
    let DaemonApp {
        pipeline,
        backend,
        config,
        models,
        notices,
        warmups,
        resources: _resources,
    } = app;
    let socket = paths.socket_path();

    for notice in &notices {
        warn!(%notice, "TTS configuration notice");
        crate::notify::Notifier::notify(&crate::notify::CommandNotifier, "Wrone", notice);
    }

    let driver = Arc::new(DictationDriver::new(
        Arc::clone(&pipeline),
        backend,
        tokio::runtime::Handle::current(),
        &config,
    ));

    for warmup in warmups {
        let name = warmup.name;
        std::thread::Builder::new()
            .name(format!("wrone-warmup-{name}"))
            .spawn(move || {
                let started = Instant::now();
                match (warmup.run)() {
                    Ok(ms) => info!(
                        engine = name,
                        elapsed_ms = ms,
                        wall_ms = started.elapsed().as_millis(),
                        "warmup finished"
                    ),
                    Err(err) => warn!(engine = name, error = %err, "warmup failed"),
                }
            })?;
    }

    let daemon = Arc::new(
        crate::daemon::Daemon::new(Arc::clone(&pipeline), &socket)
            .with_models(models)
            .with_config_path(config_path)
            .with_dictation(Arc::clone(&driver) as Arc<dyn DictationOperations>),
    );

    let runner = {
        let daemon = Arc::clone(&daemon);
        tokio::spawn(async move { daemon.run().await })
    };
    let mut runner = runner;
    let loop_error = tokio::select! {
        joined = &mut runner => {
            match joined {
                Ok(Ok(())) => {
                    info!("daemon loop stopped");
                    None
                }
                Ok(Err(err)) => {
                    warn!(error = %err, "daemon loop failed");
                    Some(err)
                }
                Err(err) => {
                    warn!(error = %err, "daemon task failed");
                    Some(WroneError::Ipc(format!("daemon task failed: {err}")))
                }
            }
        }
        _ = shutdown_signal() => {
            info!("shutdown signal received");
            daemon.request_shutdown();
            match tokio::time::timeout(Duration::from_secs(2), &mut runner).await {
                Ok(Ok(Ok(()))) => info!("socket server stopped"),
                Ok(Ok(Err(err))) => warn!(error = %err, "socket server stopped with an error"),
                Ok(Err(err)) => warn!(error = %err, "socket server task failed"),
                Err(_) => warn!("socket server did not stop within 2 s"),
            }
            None
        }
    };

    driver.shutdown();
    let _ = pipeline.stop_speaking();
    // Only remove a socket we actually own. A bind failure (for example a
    // regular file at the path) must not delete the user's file.
    #[cfg(unix)]
    if let Ok(meta) = tokio::fs::symlink_metadata(&socket).await
        && {
            use std::os::unix::fs::FileTypeExt;
            meta.file_type().is_socket()
        }
    {
        let _ = tokio::fs::remove_file(&socket).await;
    }
    // `_resources` drops here, after the driver stopped using the engines;
    // its `LlamaServer` kills and reaps the child (F-07).
    if let Some(err) = loop_error {
        return Err(err);
    }
    info!("daemon stopped");
    Ok(())
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut term = match signal(SignalKind::terminate()) {
            Ok(signal) => signal,
            Err(err) => {
                warn!(error = %err, "cannot install SIGTERM handler");
                let _ = tokio::signal::ctrl_c().await;
                return;
            }
        };
        tokio::select! {
            _ = term.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

struct PidFile {
    path: PathBuf,
}

impl PidFile {
    fn create(path: PathBuf) -> Result<Self> {
        if let Ok(contents) = std::fs::read_to_string(&path)
            && let Ok(pid) = contents.trim().parse::<u32>()
            && daemon_is_alive(pid)
        {
            return Err(WroneError::Config(format!(
                "another wrone daemon is already running (pid {pid})"
            )));
        }
        std::fs::write(&path, std::process::id().to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut permissions = std::fs::metadata(&path)?.permissions();
            permissions.set_mode(0o600);
            std::fs::set_permissions(&path, permissions)?;
        }
        Ok(Self { path })
    }
}

impl Drop for PidFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

fn daemon_is_alive(pid: u32) -> bool {
    if pid == 0 || !Path::new(&format!("/proc/{pid}")).exists() {
        return false;
    }
    std::fs::read(format!("/proc/{pid}/cmdline"))
        .map(|bytes| {
            bytes
                .split(|byte| *byte == 0)
                .any(|arg| arg == b"daemon".as_slice())
        })
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PipelineDeps;
    use crate::daemon::request_once;
    use tokio::sync::broadcast;
    use wrone_asr::mock::MockAsr;
    use wrone_audio::NullSink;
    use wrone_foundation::contracts::CoreEvent;
    use wrone_foundation::ipc::{DictationMode, Request, Response};
    use wrone_llm::mock::MockRewriter;
    use wrone_tts::mock::MockTts;

    fn config(vad: bool) -> WroneConfig {
        let mut config = WroneConfig::default();
        config.audio.vad_enabled = vad;
        config.audio.max_recording_seconds = 10;
        config
    }

    fn chunk(rate: u32, amplitude: f32) -> AudioChunk {
        AudioChunk::new(rate, vec![amplitude; (rate as usize / 50).max(1)]).unwrap()
    }

    fn context(
        config: WroneConfig,
        backend: Arc<dyn CaptureBackend>,
    ) -> (tokio::runtime::Runtime, Arc<Pipeline>, DictationDriver) {
        let pipeline = Arc::new(Pipeline::new(
            config.clone(),
            PipelineDeps {
                asr: Arc::new(MockAsr::new("你好世界", "你好")),
                rewriter: Arc::new(MockRewriter::success("你好，世界。")),
                tts: Arc::new(MockTts::new()),
                sink: Arc::new(NullSink),
                finalizer: None,
                tts_factory: None,
            },
        ));
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let driver = DictationDriver::new(
            Arc::clone(&pipeline),
            backend,
            runtime.handle().clone(),
            &config,
        );
        (runtime, pipeline, driver)
    }

    fn next_final(
        runtime: &tokio::runtime::Runtime,
        events: &mut broadcast::Receiver<CoreEvent>,
        timeout: Duration,
    ) -> (String, bool) {
        runtime.block_on(async {
            let deadline = tokio::time::Instant::now() + timeout;
            loop {
                let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
                match tokio::time::timeout(remaining, events.recv()).await {
                    Ok(Ok(CoreEvent::FinalText { text, used_llm })) => return (text, used_llm),
                    Ok(Ok(_)) => {}
                    Ok(Err(err)) => panic!("event stream ended: {err}"),
                    Err(_) => panic!("timed out waiting for FinalText"),
                }
            }
        })
    }

    fn wait_idle(runtime: &tokio::runtime::Runtime, pipeline: &Pipeline) {
        wait_state(runtime, pipeline, PipelineState::Idle);
    }

    #[test]
    fn backlog_overflow_is_an_explicit_error_even_after_drain() {
        assert!(continuous_backlog_error(false).is_none());
        let err = continuous_backlog_error(true).expect("overflow must fail");
        let text = err.to_string();
        assert!(text.contains("backlog exceeded"), "{text}");
        assert!(text.contains("instead of dropping audio"), "{text}");
    }

    fn wait_state(runtime: &tokio::runtime::Runtime, pipeline: &Pipeline, expected: PipelineState) {
        runtime.block_on(async {
            let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
            while tokio::time::Instant::now() < deadline {
                if pipeline.state() == expected {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            panic!(
                "pipeline did not reach {expected:?} (state {:?})",
                pipeline.state()
            );
        });
    }

    #[test]
    fn driver_commits_the_rewritten_transcript() {
        let backend = Arc::new(MockCaptureBackend::fixed(vec![
            chunk(16_000, 0.3),
            chunk(16_000, 0.3),
        ]));
        let (_runtime, pipeline, driver) = context(config(false), backend);
        let mut events = pipeline.subscribe();

        driver
            .start_dictation(DictationMode::Toggle, false)
            .unwrap();
        let (text, used_llm) = next_final(&_runtime, &mut events, Duration::from_secs(5));
        assert_eq!(text, "你好，世界。");
        assert!(used_llm);
        wait_idle(&_runtime, &pipeline);
        assert_eq!(
            pipeline.latest_transcript().as_deref(),
            Some("你好，世界。")
        );
    }

    #[test]
    fn stop_finalizes_a_blocked_capture() {
        let backend = Arc::new(MockCaptureBackend::endless(
            chunk(16_000, 0.0),
            Duration::from_millis(20),
        ));
        let (_runtime, pipeline, driver) = context(config(false), backend);
        let mut events = pipeline.subscribe();

        driver
            .start_dictation(DictationMode::Toggle, false)
            .unwrap();
        std::thread::sleep(Duration::from_millis(80));
        assert_eq!(pipeline.state(), PipelineState::Listening);
        driver.stop_dictation().unwrap();

        let (text, _) = next_final(&_runtime, &mut events, Duration::from_secs(5));
        assert_eq!(text, "你好，世界。");
        wait_idle(&_runtime, &pipeline);
    }

    #[test]
    fn cancel_commits_nothing() {
        let backend = Arc::new(MockCaptureBackend::endless(
            chunk(16_000, 0.0),
            Duration::from_millis(20),
        ));
        let (_runtime, pipeline, driver) = context(config(false), backend);
        let mut events = pipeline.subscribe();

        driver
            .start_dictation(DictationMode::Toggle, false)
            .unwrap();
        driver.cancel().unwrap();
        assert_eq!(pipeline.state(), PipelineState::Idle);
        std::thread::sleep(Duration::from_millis(150));

        while let Ok(event) = events.try_recv() {
            assert!(
                !matches!(event, CoreEvent::FinalText { .. }),
                "cancel must not commit text"
            );
        }
        assert!(pipeline.latest_transcript().is_none());
    }

    #[test]
    fn continuous_session_commits_each_sentence_and_stays_armed() {
        let mut chunks = Vec::new();
        for _ in 0..50 {
            chunks.push(chunk(16_000, 0.3));
        }
        for _ in 0..40 {
            chunks.push(chunk(16_000, 0.0));
        }
        for _ in 0..50 {
            chunks.push(chunk(16_000, 0.3));
        }
        for _ in 0..40 {
            chunks.push(chunk(16_000, 0.0));
        }
        let backend = Arc::new(MockCaptureBackend::fixed(chunks));
        let (runtime, pipeline, driver) = context(config(true), backend);
        let mut events = pipeline.subscribe();

        driver
            .start_dictation(DictationMode::Continuous, false)
            .unwrap();
        for index in 0..2 {
            let (text, used_llm) = next_final(&runtime, &mut events, Duration::from_secs(5));
            assert_eq!(text, "你好，世界。", "sentence {index}");
            assert!(used_llm);
            wait_state(&runtime, &pipeline, PipelineState::Listening);
        }
        wait_idle(&runtime, &pipeline);
        assert_eq!(
            pipeline.latest_transcript().as_deref(),
            Some("你好，世界。")
        );
    }

    #[test]
    fn continuous_mode_forces_vad_even_when_config_disables_it() {
        let mut chunks = Vec::new();
        for _ in 0..50 {
            chunks.push(chunk(16_000, 0.3));
        }
        for _ in 0..40 {
            chunks.push(chunk(16_000, 0.0));
        }
        for _ in 0..50 {
            chunks.push(chunk(16_000, 0.3));
        }
        for _ in 0..40 {
            chunks.push(chunk(16_000, 0.0));
        }
        let backend = Arc::new(MockCaptureBackend::fixed(chunks));
        let (runtime, pipeline, driver) = context(config(false), backend);
        let mut events = pipeline.subscribe();

        driver
            .start_dictation(DictationMode::Continuous, false)
            .unwrap();
        for _ in 0..2 {
            let (text, _) = next_final(&runtime, &mut events, Duration::from_secs(5));
            assert_eq!(text, "你好，世界。");
        }
        wait_idle(&runtime, &pipeline);
    }

    #[test]
    fn continuous_without_speech_returns_to_idle_silently() {
        let backend = Arc::new(MockCaptureBackend::endless(
            chunk(16_000, 0.0),
            Duration::from_millis(20),
        ));
        let (runtime, pipeline, driver) = context(config(false), backend);
        let mut events = pipeline.subscribe();

        driver
            .start_dictation(DictationMode::Continuous, false)
            .unwrap();
        std::thread::sleep(Duration::from_millis(120));
        driver.stop_dictation().unwrap();
        wait_idle(&runtime, &pipeline);

        let mut errors = Vec::new();
        while let Ok(event) = events.try_recv() {
            assert!(
                !matches!(event, CoreEvent::FinalText { .. }),
                "silence must not commit"
            );
            if let CoreEvent::Error { message } = event {
                errors.push(message);
            }
        }
        assert!(errors.is_empty(), "silence must end quietly: {errors:?}");
        assert!(pipeline.latest_transcript().is_none());
    }

    #[test]
    fn continuous_stop_finalizes_the_last_sentence() {
        let backend = Arc::new(MockCaptureBackend::endless(
            chunk(16_000, 0.3),
            Duration::from_millis(20),
        ));
        let (runtime, pipeline, driver) = context(config(true), backend);
        let mut events = pipeline.subscribe();

        driver
            .start_dictation(DictationMode::Continuous, false)
            .unwrap();
        std::thread::sleep(Duration::from_millis(250));
        assert_eq!(pipeline.state(), PipelineState::Listening);
        driver.stop_dictation().unwrap();

        let (text, _) = next_final(&runtime, &mut events, Duration::from_secs(5));
        assert_eq!(text, "你好，世界。");
        wait_idle(&runtime, &pipeline);
    }

    #[test]
    fn continuous_cancel_does_not_report_an_error() {
        let backend = Arc::new(MockCaptureBackend::endless(
            chunk(16_000, 0.3),
            Duration::from_millis(20),
        ));
        let (runtime, pipeline, driver) = context(config(true), backend);
        let mut events = pipeline.subscribe();

        driver
            .start_dictation(DictationMode::Continuous, false)
            .unwrap();
        wait_state(&runtime, &pipeline, PipelineState::Listening);
        std::thread::sleep(Duration::from_millis(100));
        driver.cancel().unwrap();
        wait_idle(&runtime, &pipeline);

        let mut errors = Vec::new();
        while let Ok(event) = events.try_recv() {
            if let CoreEvent::Error { message } = event {
                errors.push(message);
            }
        }
        assert!(errors.is_empty(), "cancel must stay quiet, got {errors:?}");
    }

    #[test]
    fn toggle_mode_keeps_the_maximum_recording_budget() {
        let backend = Arc::new(MockCaptureBackend::endless(
            chunk(16_000, 0.0),
            Duration::from_millis(20),
        ));
        let (_runtime, pipeline, driver) = context(config(true), backend);

        driver
            .start_dictation(DictationMode::Toggle, false)
            .unwrap();
        std::thread::sleep(Duration::from_millis(160));
        assert_eq!(
            pipeline.state(),
            PipelineState::Listening,
            "toggle sessions keep the maximum recording budget"
        );
        driver.cancel().unwrap();
    }

    #[test]
    fn double_start_is_rejected_until_the_worker_exits() {
        let backend = Arc::new(MockCaptureBackend::endless(
            chunk(16_000, 0.0),
            Duration::from_millis(20),
        ));
        let (_runtime, pipeline, driver) = context(config(false), backend);

        driver
            .start_dictation(DictationMode::Toggle, false)
            .unwrap();
        let err = driver
            .start_dictation(DictationMode::Toggle, false)
            .unwrap_err();
        assert!(matches!(err, WroneError::Busy(_)), "{err}");
        driver.cancel().unwrap();
        assert_eq!(pipeline.state(), PipelineState::Idle);
    }

    #[test]
    fn a_finished_worker_slot_is_reclaimed_for_continuous_restart() {
        // W-038: the pipeline announces Idle inside the commit, but the audio
        // worker clears `active` only when it returns. A continuous re-arm can
        // land in that window; a ready session that already left the pipeline
        // Idle must be reclaimed instead of rejecting the next utterance.
        let backend = Arc::new(MockCaptureBackend::fixed(vec![
            chunk(16_000, 0.3),
            chunk(16_000, 0.3),
        ]));
        let (_runtime, pipeline, driver) = context(config(false), backend);
        {
            let mut slot = driver.active.lock();
            *slot = Some(ActiveSession {
                id: 0,
                mode: DictationMode::Toggle,
                stop: Arc::new(AtomicBool::new(false)),
                control: Some(CaptureHandle::Flag(Arc::new(AtomicBool::new(false)))),
                join: None,
            });
        }
        assert_eq!(pipeline.state(), PipelineState::Idle);
        driver
            .start_dictation(DictationMode::Toggle, false)
            .unwrap();
        driver.cancel().unwrap();
        assert_eq!(pipeline.state(), PipelineState::Idle);
    }

    #[test]
    fn vad_endpoint_stops_capture_without_a_stop_request() {
        let mut chunks = Vec::new();
        for _ in 0..50 {
            chunks.push(chunk(16_000, 0.3));
        }
        for _ in 0..40 {
            chunks.push(chunk(16_000, 0.0));
        }
        let backend = Arc::new(MockCaptureBackend::fixed(chunks));
        let (_runtime, pipeline, driver) = context(config(true), backend);
        let mut events = pipeline.subscribe();

        driver
            .start_dictation(DictationMode::Toggle, false)
            .unwrap();
        let (text, _) = next_final(&_runtime, &mut events, Duration::from_secs(5));
        assert_eq!(text, "你好，世界。");
        wait_idle(&_runtime, &pipeline);
    }

    #[test]
    fn vad_options_follow_the_hot_endpoint_silence_value() {
        let backend = Arc::new(MockCaptureBackend::endless(
            chunk(16_000, 0.0),
            Duration::from_millis(20),
        ));
        let (_runtime, pipeline, driver) = context(config(true), backend);
        let mut desired = pipeline.config();
        desired.asr.endpoint_silence_ms = 4_321;
        pipeline.apply_config(desired, |_config| Ok(())).unwrap();

        let vad = driver.vad_options().expect("VAD should be enabled");
        assert_eq!(vad.endpoint_silence_ms, 4_321);
    }

    #[test]
    fn single_mode_forces_vad_even_when_the_config_disables_it() {
        let mut chunks = Vec::new();
        for _ in 0..50 {
            chunks.push(chunk(16_000, 0.3));
        }
        for _ in 0..40 {
            chunks.push(chunk(16_000, 0.0));
        }
        let backend = Arc::new(MockCaptureBackend::fixed(chunks));
        let (_runtime, pipeline, driver) = context(config(false), backend);
        let mut events = pipeline.subscribe();

        driver
            .start_dictation(DictationMode::Single, false)
            .unwrap();
        let (text, _) = next_final(&_runtime, &mut events, Duration::from_secs(5));
        assert_eq!(text, "你好，世界。");
        wait_idle(&_runtime, &pipeline);
    }

    #[test]
    fn raw_single_skips_the_rewriter_and_history() {
        let mut chunks = Vec::new();
        for _ in 0..50 {
            chunks.push(chunk(16_000, 0.3));
        }
        for _ in 0..40 {
            chunks.push(chunk(16_000, 0.0));
        }
        let backend = Arc::new(MockCaptureBackend::fixed(chunks));
        let (_runtime, pipeline, driver) = context(config(false), backend);
        let mut events = pipeline.subscribe();

        driver.start_dictation(DictationMode::Single, true).unwrap();
        let (text, used_llm) = next_final(&_runtime, &mut events, Duration::from_secs(5));
        assert_eq!(text, "你好世界");
        assert!(!used_llm);
        assert!(pipeline.history().is_empty());
        wait_idle(&_runtime, &pipeline);
    }

    #[test]
    fn raw_mode_is_rejected_outside_single_shot() {
        let backend = Arc::new(MockCaptureBackend::endless(
            chunk(16_000, 0.0),
            Duration::from_millis(20),
        ));
        let (_runtime, _pipeline, driver) = context(config(false), backend);
        for mode in [
            DictationMode::Toggle,
            DictationMode::PushToTalk,
            DictationMode::Continuous,
        ] {
            let err = driver.start_dictation(mode, true).unwrap_err();
            assert!(err.to_string().contains("raw dictation"), "{err}");
        }
    }

    #[test]
    fn daemon_routes_dictation_through_the_driver() {
        let backend = Arc::new(MockCaptureBackend::endless(
            chunk(16_000, 0.0),
            Duration::from_millis(20),
        ));
        let (runtime, pipeline, driver) = context(config(false), backend);
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("daemon.sock");
        let daemon = Arc::new(
            crate::Daemon::new(Arc::clone(&pipeline), &socket)
                .with_dictation(Arc::new(driver) as Arc<dyn DictationOperations>),
        );
        let runner = {
            let daemon = Arc::clone(&daemon);
            runtime.spawn(async move { daemon.run().await })
        };
        runtime.block_on(async {
            for _ in 0..100 {
                if socket.exists() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        });
        assert!(socket.exists(), "daemon socket was not created");

        let start = runtime
            .block_on(request_once(
                &socket,
                Request::StartDictation {
                    mode: DictationMode::Toggle,
                    raw: false,
                },
            ))
            .unwrap();
        assert_eq!(start, Response::Ok, "start failed");
        std::thread::sleep(Duration::from_millis(80));
        let stop = runtime
            .block_on(request_once(&socket, Request::StopDictation))
            .unwrap();
        assert_eq!(stop, Response::Ok, "stop failed");

        runtime.block_on(async {
            let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
            while tokio::time::Instant::now() < deadline {
                let state = request_once(&socket, Request::GetState).await.unwrap();
                if matches!(
                    state,
                    Response::State {
                        state: PipelineState::Idle,
                        ..
                    }
                ) && pipeline.latest_transcript().is_some()
                {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            panic!(
                "daemon did not finish the dictation (state {:?}, transcript {:?})",
                pipeline.state(),
                pipeline.latest_transcript()
            );
        });
        assert_eq!(
            pipeline.latest_transcript().as_deref(),
            Some("你好，世界。")
        );

        daemon.request_shutdown();
        runtime
            .block_on(runner)
            .expect("daemon task panicked")
            .expect("daemon loop failed");
        assert!(!socket.exists(), "socket was not removed on shutdown");
    }

    #[test]
    fn pid_file_is_private_and_removed_on_drop() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("daemon.pid");
        {
            let _pid = PidFile::create(path.clone()).unwrap();
            assert!(path.is_file());
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
                assert_eq!(mode, 0o600);
            }
        }
        assert!(!path.exists());
    }

    #[test]
    fn assemble_without_features_requires_explicit_mock() {
        let paths = WronePaths {
            config_dir: PathBuf::from("/tmp/opencode/wrone-cfg"),
            data_dir: PathBuf::from("/tmp/opencode/wrone-data"),
            cache_dir: PathBuf::from("/tmp/opencode/wrone-cache"),
            runtime_dir: PathBuf::from("/tmp/opencode/wrone-run"),
        };
        let err = match assemble(&paths, WroneConfig::default(), false) {
            Ok(_) => panic!("real assembly must not succeed without models"),
            Err(err) => err,
        };
        if cfg!(all(feature = "sherpa", feature = "llama")) {
            // Real assembly fails on the missing model, never silently mocks.
            assert!(
                matches!(err, WroneError::ModelMissing(_) | WroneError::Config(_)),
                "{err}"
            );
        } else {
            assert!(err.to_string().contains("--features sherpa,llama"), "{err}");
        }
        let app = assemble(&paths, WroneConfig::default(), true).unwrap();
        assert_eq!(app.pipeline.state(), PipelineState::Idle);
    }
}
