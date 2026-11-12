//! Minimal IPC client for the tray (W-017).
//!
//! The tray keeps one long-lived connection open to receive daemon events and
//! reconnects with exponential backoff if the daemon restarts. Menu clicks use
//! short-lived one-shot connections so responses and events never interleave.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::sync::mpsc::UnboundedSender;
use tokio::time::sleep;
use uuid::Uuid;
use wrone_foundation::contracts::PipelineState;
use wrone_foundation::ipc::{Envelope, Event, Packet, Request, Response, decode_line, encode_line};

pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(3);
/// `SetConfig` may rebuild a TTS strategy and fsync the config before it
/// answers. The whole exchange gets one deadline; a per-line deadline would
/// keep resetting if the daemon emitted events while it worked, and could
/// report a false failure after the update was already committed (ADR-015).
pub const CONFIG_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
pub const RECONNECT_INITIAL: Duration = Duration::from_millis(200);
pub const RECONNECT_MAX: Duration = Duration::from_secs(5);

/// State changes the tray cares about. Transcript text and prompts never enter
/// this channel, so F-03 does not depend on how the tray logs.
#[derive(Debug, Clone, PartialEq)]
pub enum TrayEvent {
    Connected,
    State(PipelineState),
    Disconnected(String),
}

#[derive(Debug, Clone)]
pub struct TrayIpc {
    socket_path: PathBuf,
}

impl TrayIpc {
    pub fn new(socket_path: impl Into<PathBuf>) -> Self {
        Self {
            socket_path: socket_path.into(),
        }
    }

    pub fn socket_path(&self) -> &Path {
        &self.socket_path
    }

    /// Send one request and wait for its response. Events emitted while the
    /// request is in flight are ignored; this connection is closed afterwards.
    ///
    /// `SetConfig` uses [`CONFIG_REQUEST_TIMEOUT`]; everything else uses
    /// [`REQUEST_TIMEOUT`].
    pub async fn request_once(&self, request: Request) -> Result<Response> {
        let timeout = if matches!(request, Request::SetConfig { .. }) {
            CONFIG_REQUEST_TIMEOUT
        } else {
            REQUEST_TIMEOUT
        };
        self.request_once_with_timeout(request, timeout).await
    }

    /// Same as [`TrayIpc::request_once`] with an explicit total deadline.
    /// The deadline covers sending the request and reading until the matching
    /// response; unrelated event lines do not extend it.
    pub async fn request_once_with_timeout(
        &self,
        request: Request,
        timeout: Duration,
    ) -> Result<Response> {
        let stream = UnixStream::connect(&self.socket_path)
            .await
            .with_context(|| {
                format!(
                    "cannot connect to the wrone daemon at {}",
                    self.socket_path.display()
                )
            })?;
        let id = Uuid::new_v4();
        let (reader, mut writer) = stream.into_split();
        let line = encode_line(&Envelope::request(id, request))?;

        let exchange = async move {
            writer
                .write_all(line.as_bytes())
                .await
                .context("cannot send the tray request")?;
            writer.flush().await.ok();

            let mut lines = BufReader::new(reader).lines();
            loop {
                let line = lines
                    .next_line()
                    .await
                    .context("cannot read the daemon response")?;
                let Some(line) = line else {
                    bail!("the daemon closed the connection before replying");
                };
                if line.trim().is_empty() {
                    continue;
                }
                let envelope = decode_line(&line)?;
                if let Packet::Response {
                    id: received,
                    response,
                } = envelope.packet
                    && received == id
                {
                    return Ok(response);
                }
            }
        };

        tokio::time::timeout(timeout, exchange)
            .await
            .map_err(|_| anyhow::anyhow!("the daemon did not answer within {timeout:?}"))?
    }

    /// Keep an event subscription alive until the receiver is dropped. Every
    /// successful (re)connection starts with `GetState`, so the tray never
    /// displays a stale icon after a daemon restart.
    pub async fn run_event_loop(&self, events: UnboundedSender<TrayEvent>) {
        let mut backoff = RECONNECT_INITIAL;
        loop {
            if events.is_closed() {
                break;
            }
            match self.forward_events(&events).await {
                Ok(()) => {
                    if events
                        .send(TrayEvent::Disconnected(
                            "daemon closed the event connection".to_string(),
                        ))
                        .is_err()
                    {
                        break;
                    }
                    backoff = RECONNECT_INITIAL;
                }
                Err(err) => {
                    tracing::warn!(
                        socket = %self.socket_path.display(),
                        error = %err,
                        "tray lost the daemon event stream"
                    );
                    if events
                        .send(TrayEvent::Disconnected(err.to_string()))
                        .is_err()
                    {
                        break;
                    }
                }
            }
            if events.is_closed() {
                break;
            }
            sleep(backoff).await;
            backoff = (backoff * 2).min(RECONNECT_MAX);
        }
    }

    async fn forward_events(&self, events: &UnboundedSender<TrayEvent>) -> Result<()> {
        let stream = UnixStream::connect(&self.socket_path)
            .await
            .with_context(|| format!("cannot connect to {}", self.socket_path.display()))?;
        let (reader, mut writer) = stream.into_split();

        let id = Uuid::new_v4();
        let line = encode_line(&Envelope::request(id, Request::GetState))?;
        writer
            .write_all(line.as_bytes())
            .await
            .context("cannot send GetState")?;
        writer.flush().await.ok();

        let mut lines = BufReader::new(reader).lines();
        loop {
            let line = lines
                .next_line()
                .await
                .context("cannot read the daemon event stream")?;
            let Some(line) = line else {
                return Ok(());
            };
            if line.trim().is_empty() {
                continue;
            }
            let envelope = decode_line(&line)?;
            match envelope.packet {
                Packet::Response {
                    id: received,
                    response,
                } if received == id => {
                    if let Response::State { state, .. } = response {
                        if events.send(TrayEvent::Connected).is_err() {
                            return Ok(());
                        }
                        if events.send(TrayEvent::State(state)).is_err() {
                            return Ok(());
                        }
                    }
                }
                Packet::Event { event } => match event {
                    Event::StateChanged { state } => {
                        if events.send(TrayEvent::State(state)).is_err() {
                            return Ok(());
                        }
                    }
                    Event::Error { .. } => {
                        if events.send(TrayEvent::State(PipelineState::Error)).is_err() {
                            return Ok(());
                        }
                    }
                    Event::PlaybackStateChanged { .. }
                    | Event::PartialText { .. }
                    | Event::FinalText { .. }
                    | Event::ModelProgress { .. } => {
                        // Transcript text is deliberately not forwarded (F-03).
                    }
                },
                Packet::Request { .. } | Packet::Response { .. } => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::UnixListener;
    use tokio::sync::mpsc::unbounded_channel;

    fn temp_socket(dir: &tempfile::TempDir) -> PathBuf {
        dir.path().join("daemon.sock")
    }

    #[tokio::test]
    async fn request_once_returns_the_matching_response() {
        let dir = tempfile::tempdir().unwrap();
        let socket = temp_socket(&dir);
        let listener = UnixListener::bind(&socket).unwrap();

        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let (reader, mut writer) = stream.into_split();
            let mut lines = BufReader::new(reader).lines();
            let line = lines.next_line().await.unwrap().unwrap();
            let envelope = decode_line(&line).unwrap();
            let Packet::Request { id, request } = envelope.packet else {
                panic!("expected a request");
            };
            assert_eq!(request, Request::GetState);
            let response = Envelope::response(
                id,
                Response::State {
                    state: PipelineState::Idle,
                    playback: wrone_foundation::contracts::PlaybackState::Idle,
                },
            );
            writer
                .write_all(encode_line(&response).unwrap().as_bytes())
                .await
                .unwrap();
        });

        let ipc = TrayIpc::new(&socket);
        let response = ipc.request_once(Request::GetState).await.unwrap();
        assert!(matches!(
            response,
            Response::State {
                state: PipelineState::Idle,
                ..
            }
        ));
        server.await.unwrap();
    }

    #[tokio::test]
    async fn request_once_reports_a_missing_daemon() {
        let dir = tempfile::tempdir().unwrap();
        let ipc = TrayIpc::new(temp_socket(&dir));
        let err = ipc.request_once(Request::GetState).await.unwrap_err();
        assert!(err.to_string().contains("cannot connect"));
    }

    #[tokio::test]
    async fn config_request_deadline_covers_the_whole_exchange() {
        let dir = tempfile::tempdir().unwrap();
        let socket = temp_socket(&dir);
        let listener = UnixListener::bind(&socket).unwrap();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let (reader, mut writer) = stream.into_split();
            let mut lines = BufReader::new(reader).lines();
            let _ = lines.next_line().await.unwrap();
            // Keep sending unrelated events: each line arrives well within the
            // per-line timeout, so only a total deadline can stop the loop.
            for _ in 0..100 {
                let event = Envelope::event(Event::StateChanged {
                    state: PipelineState::Idle,
                });
                if writer
                    .write_all(encode_line(&event).unwrap().as_bytes())
                    .await
                    .is_err()
                {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        });

        let ipc = TrayIpc::new(&socket);
        let started = std::time::Instant::now();
        let err = ipc
            .request_once_with_timeout(
                Request::SetConfig {
                    config: Box::new(wrone_foundation::config::WroneConfig::default()),
                },
                Duration::from_millis(150),
            )
            .await
            .unwrap_err();

        assert!(err.to_string().contains("did not answer within"), "{err}");
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "total deadline did not fire: {:?}",
            started.elapsed()
        );
        server.abort();
    }

    #[tokio::test]
    async fn set_config_waits_longer_than_the_general_request_timeout() {
        let dir = tempfile::tempdir().unwrap();
        let socket = temp_socket(&dir);
        let listener = UnixListener::bind(&socket).unwrap();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let (reader, mut writer) = stream.into_split();
            let mut lines = BufReader::new(reader).lines();
            let line = lines.next_line().await.unwrap().unwrap();
            let envelope = decode_line(&line).unwrap();
            let Packet::Request { id, request } = envelope.packet else {
                panic!("expected a request");
            };
            assert!(matches!(request, Request::SetConfig { .. }));
            // A quality rebuild can take several seconds. This is longer than
            // REQUEST_TIMEOUT; the old per-line deadline failed here even
            // though the daemon had already committed the update.
            tokio::time::sleep(Duration::from_millis(3_200)).await;
            let response = Envelope::response(
                id,
                Response::ConfigApplied {
                    applied: vec!["tts.speed".into()],
                    restart_required: Vec::new(),
                    notices: Vec::new(),
                },
            );
            writer
                .write_all(encode_line(&response).unwrap().as_bytes())
                .await
                .unwrap();
        });

        let ipc = TrayIpc::new(&socket);
        let response = ipc
            .request_once(Request::SetConfig {
                config: Box::new(wrone_foundation::config::WroneConfig::default()),
            })
            .await
            .unwrap();

        assert!(matches!(response, Response::ConfigApplied { .. }));
        server.await.unwrap();
    }

    #[tokio::test]
    async fn event_loop_reports_state_and_reconnects() {
        let dir = tempfile::tempdir().unwrap();
        let socket = temp_socket(&dir);
        let listener = UnixListener::bind(&socket).unwrap();
        let (events_tx, mut events_rx) = unbounded_channel();
        let ipc = TrayIpc::new(&socket);
        let task = tokio::spawn(async move { ipc.run_event_loop(events_tx).await });

        for state in [PipelineState::Listening, PipelineState::Error] {
            let (stream, _) = listener.accept().await.unwrap();
            let (reader, mut writer) = stream.into_split();
            let mut lines = BufReader::new(reader).lines();
            let line = lines.next_line().await.unwrap().unwrap();
            let envelope = decode_line(&line).unwrap();
            let Packet::Request { id, request } = envelope.packet else {
                panic!("expected a request");
            };
            assert_eq!(request, Request::GetState);
            let response = Envelope::response(
                id,
                Response::State {
                    state: PipelineState::Idle,
                    playback: wrone_foundation::contracts::PlaybackState::Idle,
                },
            );
            writer
                .write_all(encode_line(&response).unwrap().as_bytes())
                .await
                .unwrap();
            let event = Envelope::event(Event::StateChanged { state });
            writer
                .write_all(encode_line(&event).unwrap().as_bytes())
                .await
                .unwrap();
            writer.shutdown().await.unwrap();
        }

        assert_eq!(events_rx.recv().await.unwrap(), TrayEvent::Connected);
        assert_eq!(
            events_rx.recv().await.unwrap(),
            TrayEvent::State(PipelineState::Idle)
        );
        assert_eq!(
            events_rx.recv().await.unwrap(),
            TrayEvent::State(PipelineState::Listening)
        );
        assert!(matches!(
            events_rx.recv().await.unwrap(),
            TrayEvent::Disconnected(_)
        ));
        assert_eq!(events_rx.recv().await.unwrap(), TrayEvent::Connected);
        assert_eq!(
            events_rx.recv().await.unwrap(),
            TrayEvent::State(PipelineState::Idle)
        );
        assert_eq!(
            events_rx.recv().await.unwrap(),
            TrayEvent::State(PipelineState::Error)
        );
        task.abort();
    }

    #[tokio::test]
    async fn transcript_events_do_not_cross_the_tray_channel() {
        let dir = tempfile::tempdir().unwrap();
        let socket = temp_socket(&dir);
        let listener = UnixListener::bind(&socket).unwrap();
        let (events_tx, mut events_rx) = unbounded_channel();
        let ipc = TrayIpc::new(&socket);
        let task = tokio::spawn(async move { ipc.run_event_loop(events_tx).await });

        let (stream, _) = listener.accept().await.unwrap();
        let (reader, mut writer) = stream.into_split();
        let mut lines = BufReader::new(reader).lines();
        let line = lines.next_line().await.unwrap().unwrap();
        let envelope = decode_line(&line).unwrap();
        let Packet::Request { id, .. } = envelope.packet else {
            panic!("expected a request");
        };
        let response = Envelope::response(
            id,
            Response::State {
                state: PipelineState::Idle,
                playback: wrone_foundation::contracts::PlaybackState::Idle,
            },
        );
        writer
            .write_all(encode_line(&response).unwrap().as_bytes())
            .await
            .unwrap();
        let secret = Envelope::event(Event::FinalText {
            text: "secret transcript".into(),
            used_llm: false,
        });
        writer
            .write_all(encode_line(&secret).unwrap().as_bytes())
            .await
            .unwrap();
        let state = Envelope::event(Event::StateChanged {
            state: PipelineState::Committing,
        });
        writer
            .write_all(encode_line(&state).unwrap().as_bytes())
            .await
            .unwrap();

        assert_eq!(events_rx.recv().await.unwrap(), TrayEvent::Connected);
        assert_eq!(
            events_rx.recv().await.unwrap(),
            TrayEvent::State(PipelineState::Idle)
        );
        assert_eq!(
            events_rx.recv().await.unwrap(),
            TrayEvent::State(PipelineState::Committing)
        );
        task.abort();
    }
}
