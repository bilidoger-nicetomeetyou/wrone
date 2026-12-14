use std::path::{Path, PathBuf};
use std::sync::Arc;

#[cfg(unix)]
use std::os::unix::fs::FileTypeExt;

use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{broadcast, mpsc, watch};
use tokio::task::JoinSet;
use wrone_foundation::config::WroneConfig;
use wrone_foundation::contracts::{CoreEvent, PipelineState, PlaybackState};
use wrone_foundation::ipc::{
    Envelope, Event, Request, Response, SpeakSource, decode_line, encode_line,
};
use wrone_foundation::models::ModelProfile;
use wrone_foundation::{Result, WroneError};

use crate::pipeline::Pipeline;
use crate::runtime::DictationOperations;

/// Cancellation-safe newline reader with a hard size cap. The pending buffer
/// lives in the struct so a `select!` that cancels `next_line` never drops
/// bytes that were already consumed from the socket.
struct LimitedLines<R> {
    reader: BufReader<R>,
    pending: Vec<u8>,
}

impl<R: AsyncRead + Unpin> LimitedLines<R> {
    fn new(reader: R) -> Self {
        Self {
            reader: BufReader::new(reader),
            pending: Vec::new(),
        }
    }

    async fn next_line(&mut self) -> std::io::Result<Option<String>> {
        loop {
            let available = self.reader.fill_buf().await?;
            if available.is_empty() {
                if self.pending.is_empty() {
                    return Ok(None);
                }
                let bytes = std::mem::take(&mut self.pending);
                return decode_utf8_line(bytes).map(Some);
            }
            let newline = available.iter().position(|byte| *byte == b'\n');
            let chunk = newline.unwrap_or(available.len());
            if self.pending.len() + chunk > wrone_foundation::ipc::MAX_IPC_LINE_BYTES {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!(
                        "IPC line exceeds {} bytes",
                        wrone_foundation::ipc::MAX_IPC_LINE_BYTES
                    ),
                ));
            }
            self.pending.extend_from_slice(&available[..chunk]);
            self.reader.consume(chunk + usize::from(newline.is_some()));
            if newline.is_some() {
                let bytes = std::mem::take(&mut self.pending);
                return decode_utf8_line(bytes).map(Some);
            }
        }
    }
}

fn decode_utf8_line(bytes: Vec<u8>) -> std::io::Result<String> {
    String::from_utf8(bytes)
        .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err))
}

/// Long-running Unix-socket server that exposes the pipeline over the
/// versioned JSON-Lines protocol in `wrone-foundation::ipc`.
pub struct Daemon {
    pipeline: Arc<Pipeline>,
    dictation: Option<Arc<dyn DictationOperations>>,
    socket_path: PathBuf,
    config_path: Option<PathBuf>,
    models: Vec<ModelProfile>,
    shutdown: watch::Sender<bool>,
}

impl Daemon {
    pub fn new(pipeline: Arc<Pipeline>, socket_path: impl Into<PathBuf>) -> Self {
        let (shutdown, _) = watch::channel(false);
        Self {
            pipeline,
            dictation: None,
            socket_path: socket_path.into(),
            config_path: None,
            models: Vec::new(),
            shutdown,
        }
    }

    pub fn with_models(mut self, models: Vec<ModelProfile>) -> Self {
        self.models = models;
        self
    }

    /// Path used to persist a successful `SetConfig` (ADR-015). Without it,
    /// runtime configuration updates are rejected rather than silently kept
    /// only in memory.
    pub fn with_config_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.config_path = Some(path.into());
        self
    }

    /// Route dictation requests through the audio worker instead of only
    /// flipping pipeline state (W-015).
    pub fn with_dictation(mut self, dictation: Arc<dyn DictationOperations>) -> Self {
        self.dictation = Some(dictation);
        self
    }

    pub fn socket_path(&self) -> &Path {
        &self.socket_path
    }

    /// Ask the accept loop and all live connections to stop.
    pub fn request_shutdown(&self) {
        let _ = self.shutdown.send(true);
    }

    pub async fn run(&self) -> Result<()> {
        let socket_path = self.socket_path.clone();
        if let Some(parent) = socket_path.parent() {
            tokio::fs::create_dir_all(parent).await.map_err(|err| {
                WroneError::Ipc(format!("cannot create {}: {err}", parent.display()))
            })?;
            set_dir_mode(parent, 0o700)?;
        }
        // A previous crash may leave a stale socket behind. Only remove a
        // socket; never remove an arbitrary file.
        match tokio::fs::symlink_metadata(&socket_path).await {
            Ok(meta) if meta.file_type().is_socket() => {
                let _ = tokio::fs::remove_file(&socket_path).await;
            }
            Ok(_) => {
                return Err(WroneError::Ipc(format!(
                    "refusing to replace non-socket path {}",
                    socket_path.display()
                )));
            }
            Err(_) => {}
        }

        let listener = UnixListener::bind(&socket_path).map_err(|err| {
            WroneError::Ipc(format!("cannot bind {}: {err}", socket_path.display()))
        })?;
        set_socket_mode(&socket_path)?;

        let pipeline = Arc::clone(&self.pipeline);
        let dictation = self.dictation.clone();
        let models = Arc::new(self.models.clone());
        let config_path = self.config_path.clone();
        let shutdown_tx = self.shutdown.clone();
        let mut shutdown_rx = self.shutdown.subscribe();
        let mut connections = JoinSet::new();

        loop {
            tokio::select! {
                changed = shutdown_rx.changed() => {
                    if changed.is_ok() {
                        break;
                    }
                }
                accepted = listener.accept() => {
                    match accepted {
                        Ok((stream, _addr)) => {
                            let pipeline = Arc::clone(&pipeline);
                            let dictation = dictation.clone();
                            let models = Arc::clone(&models);
                            let config_path = config_path.clone();
                            let shutdown = shutdown_rx.clone();
                            let shutdown_tx = shutdown_tx.clone();
                            connections.spawn(async move {
                                if let Err(err) = serve_connection(
                                    stream,
                                    pipeline,
                                    dictation,
                                    models,
                                    config_path,
                                    shutdown,
                                    shutdown_tx,
                                )
                                .await
                                {
                                    tracing::debug!(error = %err, "IPC connection ended");
                                }
                            });
                        }
                        Err(err) => {
                            tracing::warn!(error = %err, "IPC accept failed");
                        }
                    }
                }
            }
        }

        let _ = tokio::fs::remove_file(&socket_path).await;
        let drain = async { while connections.join_next().await.is_some() {} };
        let _ = tokio::time::timeout(std::time::Duration::from_secs(2), drain).await;
        connections.abort_all();
        Ok(())
    }
}

#[cfg(unix)]
fn set_socket_mode(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let mut perms = std::fs::metadata(path)?.permissions();
    perms.set_mode(0o600);
    std::fs::set_permissions(path, perms)?;
    Ok(())
}

#[cfg(not(unix))]
fn set_socket_mode(_path: &Path) -> Result<()> {
    Ok(())
}

#[cfg(unix)]
fn set_dir_mode(path: &Path, mode: u32) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let mut perms = std::fs::metadata(path)?.permissions();
    perms.set_mode(mode);
    std::fs::set_permissions(path, perms)?;
    Ok(())
}

#[cfg(not(unix))]
fn set_dir_mode(_path: &Path, _mode: u32) -> Result<()> {
    Ok(())
}

async fn serve_connection(
    stream: UnixStream,
    pipeline: Arc<Pipeline>,
    dictation: Option<Arc<dyn DictationOperations>>,
    models: Arc<Vec<ModelProfile>>,
    config_path: Option<PathBuf>,
    mut shutdown: watch::Receiver<bool>,
    shutdown_tx: watch::Sender<bool>,
) -> Result<()> {
    let (reader, writer) = stream.into_split();
    let (tx, mut rx) = mpsc::channel::<Envelope>(64);

    let writer_task = tokio::spawn(async move {
        let mut writer = writer;
        while let Some(envelope) = rx.recv().await {
            match encode_line(&envelope) {
                Ok(line) => {
                    if writer.write_all(line.as_bytes()).await.is_err() {
                        break;
                    }
                }
                Err(err) => {
                    tracing::warn!(error = %err, "cannot encode IPC response");
                    break;
                }
            }
        }
        let _ = writer.shutdown().await;
    });

    let event_tx = tx.clone();
    let mut events = pipeline.subscribe();
    let mut event_shutdown = shutdown.clone();
    let event_task = tokio::spawn(async move {
        loop {
            tokio::select! {
                changed = event_shutdown.changed() => {
                    if changed.is_ok() {
                        break;
                    }
                }
                event = events.recv() => {
                    match event {
                        Ok(event) => {
                            if let Some(event) = map_event(event)
                                && event_tx.send(Envelope::event(event)).await.is_err()
                            {
                                break;
                            }
                        }
                        Err(broadcast::error::RecvError::Lagged(skipped)) => {
                            tracing::warn!(skipped, "IPC event subscriber lagged");
                        }
                        Err(broadcast::error::RecvError::Closed) => break,
                    }
                }
            }
        }
    });

    let mut lines = LimitedLines::new(reader);
    let mut close_after_reply = false;
    loop {
        tokio::select! {
            changed = shutdown.changed() => {
                if changed.is_ok() {
                    break;
                }
            }
            line = lines.next_line() => {
                let line = match line {
                    Ok(Some(line)) => line,
                    Ok(None) => break,
                    Err(err) => {
                        tracing::debug!(error = %err, "IPC read failed");
                        break;
                    }
                };
                if line.trim().is_empty() {
                    continue;
                }
                let response = match decode_line(&line) {
                    Ok(envelope) => match envelope.packet {
                        wrone_foundation::ipc::Packet::Request { id, request } => {
                            let is_shutdown = matches!(request, Request::Shutdown);
                            let response = handle_request(
                                &pipeline,
                                dictation.as_deref(),
                                &models,
                                config_path.as_deref(),
                                request,
                            )
                            .await;
                            let envelope = Envelope::response(id, response);
                            if is_shutdown {
                                close_after_reply = true;
                            }
                            envelope
                        }
                        _ => Envelope::response(
                            uuid::Uuid::nil(),
                            Response::Error {
                                code: "protocol".into(),
                                message: "expected a request packet".into(),
                            },
                        ),
                    },
                    Err(err) => Envelope::response(
                        uuid::Uuid::nil(),
                        Response::Error {
                            code: "protocol".into(),
                            message: err.to_string(),
                        },
                    ),
                };
                if tx.send(response).await.is_err() {
                    break;
                }
                if close_after_reply {
                    match dictation.as_deref() {
                        Some(operations) => {
                            let _ = operations.cancel();
                        }
                        None => {
                            pipeline.cancel().ok();
                        }
                    }
                    let _ = shutdown_tx.send(true);
                    // Give the writer task a chance to flush the Ok response.
                    tokio::time::sleep(std::time::Duration::from_millis(25)).await;
                    break;
                }
            }
        }
    }

    drop(tx);
    let _ = event_task.await;
    let _ = writer_task.await;
    Ok(())
}

async fn handle_request(
    pipeline: &Arc<Pipeline>,
    dictation: Option<&dyn DictationOperations>,
    models: &[ModelProfile],
    config_path: Option<&Path>,
    request: Request,
) -> Response {
    let result = match request {
        Request::Hello { .. } => Ok(Response::Hello {
            server: "wrone-daemon".into(),
            protocol_version: wrone_foundation::PROTOCOL_VERSION,
        }),
        Request::GetState => Ok(Response::State {
            state: dictation.map_or_else(|| pipeline.state(), |ops| ops.state()),
            playback: playback_state(pipeline.state()),
        }),
        Request::StartDictation { mode, raw } => match dictation {
            Some(operations) => operations.start_dictation(mode, raw).map(|()| Response::Ok),
            None => pipeline.begin_dictation().map(|()| Response::Ok),
        },
        Request::StopDictation => match dictation {
            Some(operations) => operations.stop_dictation().map(|()| Response::Ok),
            None => pipeline.finish_listening().map(|()| Response::Ok),
        },
        Request::Cancel => match dictation {
            Some(operations) => operations.cancel().map(|()| Response::Ok),
            None => pipeline.cancel().map(|()| Response::Ok),
        },
        Request::Speak { text, source } => match (text, source) {
            (Some(text), _) => pipeline.speak_text(&text).map(|()| Response::Ok),
            (None, SpeakSource::LastTranscript) => match pipeline.latest_transcript() {
                Some(text) => pipeline.speak_text(&text).map(|()| Response::Ok),
                None => Err(WroneError::Ipc(
                    "no committed transcript is available yet".into(),
                )),
            },
            // W-037 decision: GNOME Wayland has no reliable offline selection
            // capture, so the tray no longer exposes this source. Keep the
            // rejection explicit for third-party IPC clients.
            (None, SpeakSource::Selection) => Err(WroneError::Unsupported(
                "selection capture is not supported; use last_transcript or explicit text (W-037)"
                    .into(),
            )),
            (None, SpeakSource::Explicit) => Err(WroneError::Ipc(
                "explicit speak requests require non-empty text".into(),
            )),
        },
        Request::StopSpeaking => match dictation {
            Some(operations) => operations.stop_speaking().map(|()| Response::Ok),
            None => pipeline.stop_speaking().map(|()| Response::Ok),
        },
        Request::GetConfig => Ok(Response::Config {
            config: Box::new(pipeline.config().clone()),
        }),
        Request::SetConfig { config } => {
            let pipeline = Arc::clone(pipeline);
            let config_path = config_path.map(Path::to_path_buf);
            // TTS policy rebuilds and fsync can block; keep them off the
            // async workers (F-04, ADR-015).
            let applied = tokio::task::spawn_blocking(move || {
                pipeline.apply_config(*config, move |desired: &WroneConfig| {
                    match config_path.as_deref() {
                        // ADR-015 promises the `config` rejection code for a
                        // failure to persist. I/O and serialization errors
                        // from the atomic writer are persistence failures.
                        Some(path) => desired.save(path).map_err(|err| match err {
                            WroneError::Config(_) => err,
                            other => WroneError::Config(format!(
                                "cannot persist the configuration: {other}"
                            )),
                        }),
                        None => Err(WroneError::Unsupported(
                            "runtime config updates require a config path".into(),
                        )),
                    }
                })
            })
            .await;
            return match applied {
                Ok(Ok(apply)) => Response::ConfigApplied {
                    applied: apply.applied,
                    restart_required: apply.restart_required,
                    notices: apply.notices,
                },
                Ok(Err(err)) => Response::Error {
                    code: error_code(&err).into(),
                    message: err.to_string(),
                },
                Err(err) => Response::Error {
                    code: "other".into(),
                    message: format!("configuration update task failed: {err}"),
                },
            };
        }
        Request::ListModels => Ok(Response::Models {
            profiles: models.to_vec(),
        }),
        Request::Shutdown => Ok(Response::Ok),
    };

    result.unwrap_or_else(|err| Response::Error {
        code: error_code(&err).into(),
        message: err.to_string(),
    })
}

fn error_code(err: &WroneError) -> &'static str {
    match err {
        WroneError::Config(_) => "config",
        WroneError::ModelMissing(_) => "model_missing",
        WroneError::Checksum(_) => "checksum",
        WroneError::Audio(_) => "audio",
        WroneError::Asr(_) => "asr",
        WroneError::Llm(_) => "llm",
        WroneError::Tts(_) => "tts",
        WroneError::Ipc(_) => "ipc",
        WroneError::Protocol(_) => "protocol",
        WroneError::Timeout(_) => "timeout",
        WroneError::Busy(_) => "busy",
        WroneError::Cancelled(_) => "cancelled",
        WroneError::Unsupported(_) => "unsupported",
        WroneError::Io(_) | WroneError::Serialization(_) | WroneError::Toml(_) => "io",
        WroneError::Other(_) => "other",
    }
}

fn playback_state(state: PipelineState) -> PlaybackState {
    match state {
        PipelineState::Speaking => PlaybackState::Playing,
        _ => PlaybackState::Idle,
    }
}

fn map_event(event: CoreEvent) -> Option<Event> {
    match event {
        CoreEvent::StateChanged { state } => Some(Event::StateChanged { state }),
        CoreEvent::PartialText { text } => Some(Event::PartialText { text }),
        CoreEvent::FinalText { text, used_llm } => Some(Event::FinalText { text, used_llm }),
        CoreEvent::PlaybackStateChanged { state } => Some(Event::PlaybackStateChanged { state }),
        CoreEvent::ModelProgress {
            profile,
            downloaded,
            total,
        } => Some(Event::ModelProgress {
            profile,
            downloaded,
            total,
        }),
        CoreEvent::Error { message } => Some(Event::Error { message }),
    }
}

/// Send one request and wait for its response. Intended for the CLI and for
/// smoke tests; callers that need events should use a long-lived connection.
pub async fn request_once(socket_path: &Path, request: Request) -> Result<Response> {
    let stream = UnixStream::connect(socket_path).await.map_err(|err| {
        WroneError::Ipc(format!("cannot connect {}: {err}", socket_path.display()))
    })?;
    let (reader, mut writer) = stream.into_split();
    let id = uuid::Uuid::new_v4();
    let line = encode_line(&Envelope::request(id, request))?;
    writer
        .write_all(line.as_bytes())
        .await
        .map_err(|err| WroneError::Ipc(format!("cannot send request: {err}")))?;

    let mut lines = LimitedLines::new(reader);
    while let Some(line) = lines
        .next_line()
        .await
        .map_err(|err| WroneError::Ipc(format!("cannot read response: {err}")))?
    {
        let envelope = decode_line(&line)?;
        if let wrone_foundation::ipc::Packet::Response { id: got, response } = envelope.packet
            && got == id
        {
            return Ok(response);
        }
    }
    Err(WroneError::Ipc("daemon closed the connection".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::io::AsyncBufReadExt;
    use wrone_asr::mock::MockAsr;
    use wrone_audio::NullSink;
    use wrone_foundation::config::WroneConfig;
    use wrone_foundation::ipc::{DictationMode, Packet};
    use wrone_llm::mock::MockRewriter;
    use wrone_tts::mock::MockTts;

    fn pipeline() -> Arc<Pipeline> {
        Arc::new(Pipeline::new(
            WroneConfig::default(),
            crate::PipelineDeps {
                asr: Arc::new(MockAsr::new("你好世界", "你好")),
                rewriter: Arc::new(MockRewriter::success("你好，世界。")),
                tts: Arc::new(MockTts::new()),
                sink: Arc::new(NullSink),
                finalizer: None,
                tts_factory: None,
            },
        ))
    }

    async fn start_daemon() -> (Arc<Daemon>, PathBuf, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("daemon.sock");
        let daemon = Arc::new(Daemon::new(pipeline(), &socket));
        let path = socket.clone();
        let runner = Arc::clone(&daemon);
        tokio::spawn(async move {
            runner.run().await.unwrap();
        });
        for _ in 0..50 {
            if path.exists() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(path.exists(), "daemon socket was not created");
        (daemon, path, dir)
    }

    #[tokio::test]
    async fn hello_and_state_round_trip() {
        let (_daemon, path, _dir) = start_daemon().await;
        let response = request_once(
            &path,
            Request::Hello {
                client: "test".into(),
            },
        )
        .await
        .unwrap();
        match response {
            Response::Hello {
                protocol_version, ..
            } => assert_eq!(protocol_version, wrone_foundation::PROTOCOL_VERSION),
            other => panic!("unexpected response: {other:?}"),
        }
        let response = request_once(&path, Request::GetState).await.unwrap();
        match response {
            Response::State { state, .. } => assert_eq!(state, PipelineState::Idle),
            other => panic!("unexpected response: {other:?}"),
        }
    }

    #[tokio::test]
    async fn speak_without_data_returns_explicit_errors() {
        let pipeline = pipeline();
        let response = handle_request(
            &pipeline,
            None,
            &[],
            None,
            Request::Speak {
                text: None,
                source: SpeakSource::LastTranscript,
            },
        )
        .await;
        match response {
            Response::Error { code, message } => {
                assert_eq!(code, "ipc");
                assert!(message.contains("no committed transcript"), "{message}");
            }
            other => panic!("unexpected response: {other:?}"),
        }

        let response = handle_request(
            &pipeline,
            None,
            &[],
            None,
            Request::Speak {
                text: None,
                source: SpeakSource::Selection,
            },
        )
        .await;
        match response {
            Response::Error { code, .. } => assert_eq!(code, "unsupported"),
            other => panic!("unexpected response: {other:?}"),
        }
    }

    #[derive(Default)]
    struct RecordingDictation {
        started: std::sync::Mutex<Option<(DictationMode, bool)>>,
    }

    impl DictationOperations for RecordingDictation {
        fn start_dictation(&self, mode: DictationMode, raw: bool) -> wrone_foundation::Result<()> {
            *self.started.lock().unwrap() = Some((mode, raw));
            Ok(())
        }

        fn stop_dictation(&self) -> wrone_foundation::Result<()> {
            Ok(())
        }

        fn cancel(&self) -> wrone_foundation::Result<()> {
            Ok(())
        }

        fn toggle_dictation(&self) -> wrone_foundation::Result<()> {
            Ok(())
        }

        fn stop_speaking(&self) -> wrone_foundation::Result<()> {
            Ok(())
        }

        fn report_error(&self, _message: &str) {}

        fn state(&self) -> PipelineState {
            PipelineState::Idle
        }
    }

    #[tokio::test]
    async fn start_dictation_forwards_continuous_mode_to_the_driver() {
        let pipeline = pipeline();
        let dictation = RecordingDictation::default();
        let response = handle_request(
            &pipeline,
            Some(&dictation),
            &[],
            None,
            Request::StartDictation {
                mode: DictationMode::Continuous,
                raw: false,
            },
        )
        .await;
        assert!(matches!(response, Response::Ok));
        assert_eq!(
            *dictation.started.lock().unwrap(),
            Some((DictationMode::Continuous, false))
        );
    }

    #[tokio::test]
    async fn concurrent_clients_are_served() {
        let (_daemon, path, _dir) = start_daemon().await;
        let (a, b) = tokio::join!(
            request_once(&path, Request::GetState),
            request_once(&path, Request::GetState)
        );
        assert!(matches!(a.unwrap(), Response::State { .. }));
        assert!(matches!(b.unwrap(), Response::State { .. }));
    }

    type EventLines = tokio::io::Lines<BufReader<tokio::net::unix::OwnedReadHalf>>;

    async fn open_event_client(path: &Path) -> (EventLines, tokio::net::unix::OwnedWriteHalf) {
        let stream = UnixStream::connect(path).await.unwrap();
        let (reader, mut writer) = stream.into_split();
        let id = uuid::Uuid::new_v4();
        let hello = Envelope::request(
            id,
            Request::Hello {
                client: "event-test".into(),
            },
        );
        writer
            .write_all(encode_line(&hello).unwrap().as_bytes())
            .await
            .unwrap();
        let mut lines = BufReader::new(reader).lines();
        let line = lines.next_line().await.unwrap().unwrap();
        assert!(matches!(
            decode_line(&line).unwrap().packet,
            Packet::Response { .. }
        ));
        (lines, writer)
    }

    async fn next_event(lines: &mut EventLines) -> Event {
        loop {
            let line = tokio::time::timeout(Duration::from_secs(2), lines.next_line())
                .await
                .expect("timed out waiting for an event")
                .unwrap()
                .unwrap();
            if let Packet::Event { event } = decode_line(&line).unwrap().packet {
                return event;
            }
        }
    }

    #[tokio::test]
    async fn state_events_are_broadcast_to_all_clients() {
        let (_daemon, path, _dir) = start_daemon().await;
        let (mut first, _first_writer) = open_event_client(&path).await;
        let (mut second, _second_writer) = open_event_client(&path).await;

        let response = request_once(
            &path,
            Request::StartDictation {
                mode: DictationMode::Toggle,
                raw: false,
            },
        )
        .await
        .unwrap();
        assert!(matches!(response, Response::Ok));

        for lines in [&mut first, &mut second] {
            match next_event(lines).await {
                Event::StateChanged { state } => {
                    assert_eq!(state, PipelineState::Listening);
                }
                other => panic!("unexpected event: {other:?}"),
            }
        }

        let response = request_once(&path, Request::Cancel).await.unwrap();
        assert!(matches!(response, Response::Ok));
    }

    #[tokio::test]
    async fn security_socket_permissions_are_private() {
        use std::os::unix::fs::PermissionsExt;

        let (_daemon, path, _dir) = start_daemon().await;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "socket mode was {mode:o}");
    }

    #[tokio::test]
    async fn bad_protocol_version_is_rejected() {
        let (_daemon, path, _dir) = start_daemon().await;
        let stream = UnixStream::connect(&path).await.unwrap();
        let (reader, mut writer) = stream.into_split();
        let bad = r#"{"version":99,"packet":{"kind":"request","id":"00000000-0000-0000-0000-000000000000","request":{"type":"get_state"}}}"#;
        writer.write_all(bad.as_bytes()).await.unwrap();
        writer.write_all(b"\n").await.unwrap();
        let mut lines = BufReader::new(reader).lines();
        let line = lines.next_line().await.unwrap().unwrap();
        let envelope = decode_line(&line).unwrap();
        match envelope.packet {
            wrone_foundation::ipc::Packet::Response { response, .. } => {
                assert!(matches!(response, Response::Error { code, .. } if code == "protocol"));
            }
            other => panic!("unexpected packet: {other:?}"),
        }
    }

    #[tokio::test]
    async fn limited_lines_caps_oversized_packets() {
        let (mut client, server) = tokio::io::duplex(64);
        let writer = tokio::spawn(async move {
            client.write_all(b"hello\n").await.unwrap();
            let oversized = vec![b'x'; wrone_foundation::ipc::MAX_IPC_LINE_BYTES + 1];
            let _ = client.write_all(&oversized).await;
            let _ = client.write_all(b"\n").await;
        });
        let mut lines = LimitedLines::new(server);
        assert_eq!(lines.next_line().await.unwrap().as_deref(), Some("hello"));
        assert!(lines.next_line().await.is_err());
        writer.abort();
    }

    #[tokio::test]
    async fn limited_lines_keeps_partial_bytes_when_cancelled() {
        let (mut client, server) = tokio::io::duplex(64);
        client.write_all(b"par").await.unwrap();
        let mut lines = LimitedLines::new(server);
        assert!(
            tokio::time::timeout(Duration::from_millis(20), lines.next_line())
                .await
                .is_err()
        );
        client.write_all(b"tial\n").await.unwrap();
        assert_eq!(lines.next_line().await.unwrap().as_deref(), Some("partial"));
    }

    #[tokio::test]
    async fn oversized_line_is_rejected_without_killing_the_daemon() {
        let (_daemon, path, _dir) = start_daemon().await;
        let stream = UnixStream::connect(&path).await.unwrap();
        let (_reader, mut writer) = stream.into_split();
        let oversized = vec![b'a'; wrone_foundation::ipc::MAX_IPC_LINE_BYTES + 1];
        // The daemon may close while the test is still writing; EPIPE is the
        // expected outcome and must not abort the assertion below.
        let _ = writer.write_all(&oversized).await;
        let _ = writer.write_all(b"\n").await;

        let response = request_once(&path, Request::GetState).await.unwrap();
        assert!(matches!(response, Response::State { .. }));
    }

    async fn start_daemon_with_pipeline(
        pipeline: Arc<Pipeline>,
        config_path: Option<PathBuf>,
    ) -> (Arc<Daemon>, PathBuf, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("daemon.sock");
        let mut daemon = Daemon::new(pipeline, &socket);
        if let Some(config_path) = config_path {
            daemon = daemon.with_config_path(config_path);
        }
        let daemon = Arc::new(daemon);
        let path = socket.clone();
        let runner = Arc::clone(&daemon);
        tokio::spawn(async move {
            runner.run().await.unwrap();
        });
        for _ in 0..50 {
            if path.exists() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(path.exists(), "daemon socket was not created");
        (daemon, path, dir)
    }

    async fn start_daemon_with_config(
        config_path: PathBuf,
    ) -> (Arc<Daemon>, PathBuf, tempfile::TempDir) {
        start_daemon_with_pipeline(pipeline(), Some(config_path)).await
    }

    #[tokio::test]
    async fn set_config_applies_hot_fields_and_persists_restart_required_fields() {
        let config_dir = tempfile::tempdir().unwrap();
        let config_path = config_dir.path().join("config.toml");
        let (_daemon, socket, _dir) = start_daemon_with_config(config_path.clone()).await;

        let Response::Config { config } = request_once(&socket, Request::GetConfig).await.unwrap()
        else {
            panic!("expected a config response");
        };
        let mut desired = *config;
        desired.tts.speed = 1.25;
        desired.tts.voice = Some("en".into());
        desired.audio.sample_rate = 48_000;

        let response = request_once(
            &socket,
            Request::SetConfig {
                config: Box::new(desired),
            },
        )
        .await
        .unwrap();
        let Response::ConfigApplied {
            applied,
            restart_required,
            notices,
        } = response
        else {
            panic!("expected config_applied, got {response:?}");
        };
        assert!(applied.iter().any(|key| key == "tts.speed"), "{applied:?}");
        assert!(applied.iter().any(|key| key == "tts.voice"), "{applied:?}");
        assert!(
            restart_required
                .iter()
                .any(|key| key == "audio.sample_rate"),
            "{restart_required:?}"
        );
        assert!(notices.is_empty(), "{notices:?}");

        // GetConfig reports the effective values, not the persisted ones.
        let Response::Config { config } = request_once(&socket, Request::GetConfig).await.unwrap()
        else {
            panic!("expected a config response");
        };
        assert!((config.tts.speed - 1.25).abs() < f32::EPSILON);
        assert_eq!(config.tts.voice.as_deref(), Some("en"));
        assert_eq!(config.audio.sample_rate, 16_000);

        // The file holds the complete desired document for the next start.
        let saved = WroneConfig::load(&config_path).unwrap();
        assert!((saved.tts.speed - 1.25).abs() < f32::EPSILON);
        assert_eq!(saved.audio.sample_rate, 48_000);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&config_path)
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600, "config mode was {mode:o}");
        }
    }

    #[tokio::test]
    async fn set_config_rejects_invalid_values_without_touching_the_file() {
        let config_dir = tempfile::tempdir().unwrap();
        let config_path = config_dir.path().join("config.toml");
        WroneConfig::default().save(&config_path).unwrap();
        let before = std::fs::read(&config_path).unwrap();
        let (_daemon, socket, _dir) = start_daemon_with_config(config_path.clone()).await;

        let mut desired = WroneConfig::default();
        desired.audio.sample_rate = 1;
        let response = request_once(
            &socket,
            Request::SetConfig {
                config: Box::new(desired),
            },
        )
        .await
        .unwrap();
        assert!(
            matches!(response, Response::Error { ref code, .. } if code == "config"),
            "{response:?}"
        );
        assert_eq!(std::fs::read(&config_path).unwrap(), before);

        let Response::Config { config } = request_once(&socket, Request::GetConfig).await.unwrap()
        else {
            panic!("expected a config response");
        };
        assert_eq!(config.audio.sample_rate, 16_000);
    }

    #[tokio::test]
    async fn set_config_is_busy_during_dictation() {
        let config_dir = tempfile::tempdir().unwrap();
        let config_path = config_dir.path().join("config.toml");
        let (_daemon, socket, _dir) = start_daemon_with_config(config_path.clone()).await;

        let response = request_once(
            &socket,
            Request::StartDictation {
                mode: DictationMode::Toggle,
                raw: false,
            },
        )
        .await
        .unwrap();
        assert!(matches!(response, Response::Ok));

        let response = request_once(
            &socket,
            Request::SetConfig {
                config: Box::new(WroneConfig::default()),
            },
        )
        .await
        .unwrap();
        assert!(
            matches!(response, Response::Error { ref code, .. } if code == "busy"),
            "{response:?}"
        );
        assert!(!config_path.exists(), "busy update must not write the file");

        let response = request_once(&socket, Request::Cancel).await.unwrap();
        assert!(matches!(response, Response::Ok));

        // After the dictation ends, the same update succeeds and persists.
        let mut desired = WroneConfig::default();
        desired.tts.speed = 1.25;
        let response = request_once(
            &socket,
            Request::SetConfig {
                config: Box::new(desired),
            },
        )
        .await
        .unwrap();
        assert!(
            matches!(response, Response::ConfigApplied { .. }),
            "{response:?}"
        );
        let saved = WroneConfig::load(&config_path).unwrap();
        assert!((saved.tts.speed - 1.25).abs() < f32::EPSILON);
    }

    #[tokio::test]
    async fn set_config_without_a_config_path_is_unsupported() {
        let (_daemon, socket, _dir) = start_daemon_with_pipeline(pipeline(), None).await;
        let mut desired = WroneConfig::default();
        desired.tts.speed = 1.25;

        let response = request_once(
            &socket,
            Request::SetConfig {
                config: Box::new(desired),
            },
        )
        .await
        .unwrap();

        assert!(
            matches!(response, Response::Error { ref code, .. } if code == "unsupported"),
            "{response:?}"
        );
    }

    #[tokio::test]
    async fn set_config_persistence_failure_is_reported_as_config() {
        let dir = tempfile::tempdir().unwrap();
        let blocker = dir.path().join("blocker");
        std::fs::write(&blocker, b"not a directory").unwrap();
        let config_path = blocker.join("config.toml");
        let (_daemon, socket, _dir) = start_daemon_with_config(config_path).await;

        let mut desired = WroneConfig::default();
        desired.tts.speed = 1.25;
        let response = request_once(
            &socket,
            Request::SetConfig {
                config: Box::new(desired),
            },
        )
        .await
        .unwrap();

        assert!(
            matches!(response, Response::Error { ref code, .. } if code == "config"),
            "{response:?}"
        );
        assert_eq!(std::fs::read(&blocker).unwrap(), b"not a directory");
        let Response::Config { config } = request_once(&socket, Request::GetConfig).await.unwrap()
        else {
            panic!("expected a config response");
        };
        assert!((config.tts.speed - 1.0).abs() < f32::EPSILON);
    }

    #[tokio::test]
    async fn set_config_tts_rebuild_failure_is_reported_as_tts() {
        let config_dir = tempfile::tempdir().unwrap();
        let config_path = config_dir.path().join("config.toml");
        let factory: crate::pipeline::TtsFactory =
            Arc::new(|_config: &WroneConfig| Err(WroneError::ModelMissing("kokoro".into())));
        let pipeline = Arc::new(Pipeline::new(
            WroneConfig::default(),
            crate::PipelineDeps {
                asr: Arc::new(MockAsr::new("你好世界", "你好")),
                rewriter: Arc::new(MockRewriter::success("unused")),
                tts: Arc::new(MockTts::new()),
                sink: Arc::new(NullSink),
                finalizer: None,
                tts_factory: Some(factory),
            },
        ));
        let (_daemon, socket, _dir) =
            start_daemon_with_pipeline(pipeline, Some(config_path.clone())).await;
        let mut desired = WroneConfig::default();
        desired.tts.quality = wrone_foundation::contracts::TtsQuality::High;

        let response = request_once(
            &socket,
            Request::SetConfig {
                config: Box::new(desired),
            },
        )
        .await
        .unwrap();

        assert!(
            matches!(response, Response::Error { ref code, .. } if code == "tts"),
            "{response:?}"
        );
        assert!(!config_path.exists(), "rejected update must not write");
    }

    #[tokio::test]
    async fn shutdown_removes_socket() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("daemon.sock");
        let daemon = Arc::new(Daemon::new(pipeline(), &socket));
        let runner = {
            let daemon = Arc::clone(&daemon);
            tokio::spawn(async move { daemon.run().await })
        };
        for _ in 0..50 {
            if socket.exists() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        request_once(&socket, Request::Shutdown).await.unwrap();
        daemon.request_shutdown();
        tokio::time::timeout(std::time::Duration::from_secs(2), runner)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert!(!socket.exists(), "socket was not removed");
    }
}
