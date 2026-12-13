//! IPC client for the wrone daemon.
//!
//! Runs on its own tokio task and never blocks a D-Bus callback (F-04). The
//! channel from the engine object is unbounded and only carries small request
//! values, so key handling stays allocation-cheap and non-blocking.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use crate::{EngineCore, EngineEffect};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio::time::{Instant, sleep};
use uuid::Uuid;
use wrone_foundation::ipc::{Envelope, Event, Packet, Request, Response, decode_line, encode_line};

/// Reconnect delay after a failed or dropped daemon connection.
const RECONNECT_DELAY: Duration = Duration::from_millis(500);
/// Minimum interval between "daemon unavailable" notifications.
const NOTICE_INTERVAL: Duration = Duration::from_secs(3);

/// Cancellation-safe newline reader with a hard size cap, mirroring the
/// daemon. Partial bytes live in the struct across `select!` cancellation.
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

/// Why a daemon connection ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ServeOutcome {
    /// The engine command channel closed, so the process is shutting down.
    Shutdown,
    /// The daemon closed its side of the socket (crash, restart or shutdown).
    /// Keep running and reconnect: the daemon may come back.
    ConnectionLost,
}

pub async fn run(
    socket: PathBuf,
    core: std::sync::Arc<Mutex<EngineCore>>,
    mut commands: UnboundedReceiver<Request>,
    effects: UnboundedSender<EngineEffect>,
) {
    let mut connected_once = false;
    let mut last_notice: Option<Instant> = None;

    loop {
        match UnixStream::connect(&socket).await {
            Ok(stream) => {
                connected_once = true;
                match serve(stream, &core, &mut commands, &effects).await {
                    Ok(ServeOutcome::Shutdown) => return,
                    Ok(ServeOutcome::ConnectionLost) => {
                        tracing::warn!("wrone daemon closed the connection; reconnecting");
                    }
                    Err(err) => {
                        tracing::warn!(error = %err, "wrone daemon connection lost");
                    }
                }
                let updates = core
                    .lock()
                    .map(|mut core| core.daemon_error("wrone 守护进程连接中断，正在重连…"))
                    .unwrap_or_default();
                send_effects(&effects, updates);
            }
            Err(err) => {
                // Silent while waiting for a daemon that never started; only
                // complain once the user actually presses a key.
                let mut pressed = false;
                while commands.try_recv().is_ok() {
                    pressed = true;
                }
                let now = Instant::now();
                let due =
                    last_notice.is_none_or(|last| now.duration_since(last) >= NOTICE_INTERVAL);
                if pressed && due {
                    let message = if connected_once {
                        format!("wrone 守护进程连接中断（{}）", socket.display())
                    } else {
                        format!(
                            "wrone 守护进程未运行（{}），请启动 wrone daemon",
                            socket.display()
                        )
                    };
                    tracing::info!(error = %err, message, "daemon unavailable");
                    let updates = core
                        .lock()
                        .map(|mut core| core.daemon_error(message))
                        .unwrap_or_default();
                    send_effects(&effects, updates);
                    last_notice = Some(now);
                }
                sleep(RECONNECT_DELAY).await;
            }
        }
    }
}

async fn serve<S>(
    stream: S,
    core: &std::sync::Arc<Mutex<EngineCore>>,
    commands: &mut UnboundedReceiver<Request>,
    effects: &UnboundedSender<EngineEffect>,
) -> std::io::Result<ServeOutcome>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let (reader, mut writer) = tokio::io::split(stream);
    let mut lines = LimitedLines::new(reader);

    send_request(
        &mut writer,
        Request::Hello {
            client: "wrone-ibus".into(),
        },
    )
    .await?;
    send_request(&mut writer, Request::GetState).await?;

    loop {
        tokio::select! {
            command = commands.recv() => match command {
                Some(request) => send_request(&mut writer, request).await?,
                None => return Ok(ServeOutcome::Shutdown),
            },
            line = lines.next_line() => match line? {
                Some(line) => {
                    // A `StateChanged(Idle)` can complete a pending focus
                    // start from inside the engine state machine.
                    if let Some(request) = handle_line(&line, core, effects) {
                        send_request(&mut writer, request).await?;
                    }
                }
                None => return Ok(ServeOutcome::ConnectionLost),
            },
        }
    }
}

async fn send_request<W>(writer: &mut W, request: Request) -> std::io::Result<()>
where
    W: AsyncWrite + Unpin,
{
    let envelope = Envelope::request(Uuid::new_v4(), request);
    let line = encode_line(&envelope)
        .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err.to_string()))?;
    writer.write_all(line.as_bytes()).await?;
    writer.flush().await
}

/// Apply one daemon packet. Returns a request that must be sent back to the
/// daemon (focus start completed by a state change), if any.
fn handle_line(
    line: &str,
    core: &Mutex<EngineCore>,
    effects: &UnboundedSender<EngineEffect>,
) -> Option<Request> {
    let envelope = match decode_line(line) {
        Ok(envelope) => envelope,
        Err(err) => {
            tracing::warn!(error = %err, "ignoring malformed daemon packet");
            return None;
        }
    };

    match envelope.packet {
        Packet::Event { event } => {
            let outcome = core
                .lock()
                .map(|mut core| core.apply_event(&event))
                .unwrap_or_default();
            send_effects(effects, outcome.effects);
            outcome.request
        }
        Packet::Response { response, .. } => match response {
            Response::Error { code, message } => {
                tracing::warn!(code, message, "daemon rejected an engine request");
                let updates = core
                    .lock()
                    .map(|mut core| core.daemon_error(format!("wrone: {message}")))
                    .unwrap_or_default();
                send_effects(effects, updates);
                None
            }
            Response::State { state, .. } => {
                let outcome = core
                    .lock()
                    .map(|mut core| core.apply_event(&Event::StateChanged { state }))
                    .unwrap_or_default();
                send_effects(effects, outcome.effects);
                outcome.request
            }
            _ => None,
        },
        Packet::Request { .. } => {
            tracing::warn!("ignoring request packet sent to the engine");
            None
        }
    }
}

fn send_effects(effects: &UnboundedSender<EngineEffect>, updates: Vec<EngineEffect>) {
    for effect in updates {
        let _ = effects.send(effect);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wrone_foundation::contracts::PipelineState;

    #[test]
    fn state_response_syncs_engine_core() {
        let core = Mutex::new(EngineCore::new());
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let json = serde_json::json!({
            "version": wrone_foundation::PROTOCOL_VERSION,
            "packet": {
                "kind": "response",
                "id": Uuid::nil(),
                "response": { "type": "state", "state": "listening", "playback": "idle" }
            }
        });
        assert!(handle_line(&json.to_string(), &core, &tx).is_none());
        assert_eq!(core.lock().unwrap().state(), PipelineState::Listening);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn error_response_is_surfaced_to_the_user() {
        let core = Mutex::new(EngineCore::new());
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let json = serde_json::json!({
            "version": wrone_foundation::PROTOCOL_VERSION,
            "packet": {
                "kind": "response",
                "id": Uuid::nil(),
                "response": { "type": "error", "code": "busy", "message": "already listening" }
            }
        });
        handle_line(&json.to_string(), &core, &tx);
        let mut notified = false;
        while let Ok(effect) = rx.try_recv() {
            if let crate::Effect::Notify(message) = effect.effect {
                assert!(message.contains("already listening"));
                notified = true;
            }
        }
        assert!(notified, "expected a notification effect");
    }

    #[test]
    fn idle_after_a_pending_start_returns_no_request() {
        let mut engine = EngineCore::new();
        let path = "/org/freedesktop/IBus/Engine/wrone/1";
        engine.enable(path);
        engine.focus_in_id(
            path,
            "/org/freedesktop/IBus/InputContext_1",
            "gtk4-im:gnome-text-editor",
        );
        engine.set_content_type(path, None, 0, 0);
        assert!(
            engine
                .apply_action(crate::ImeAction::ToggleDictation)
                .request
                .is_some()
        );
        // The start is waiting for Listening; a stale Idle must not disarm it.
        let core = Mutex::new(engine);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let json = serde_json::json!({
            "version": wrone_foundation::PROTOCOL_VERSION,
            "packet": {
                "kind": "event",
                "event": { "type": "state_changed", "state": "idle" }
            }
        });
        assert!(handle_line(&json.to_string(), &core, &tx).is_none());
        assert!(core.lock().unwrap().is_active());
    }

    #[tokio::test]
    async fn daemon_eof_is_a_connection_loss() {
        // A SIGKILLed daemon closes the socket without an error. The engine
        // must treat that as a reconnectable loss, not as a shutdown.
        let (mut client, server) = tokio::io::duplex(4096);
        client.shutdown().await.unwrap();
        let core = std::sync::Arc::new(Mutex::new(EngineCore::new()));
        let (_tx, mut commands) = tokio::sync::mpsc::unbounded_channel();
        let (effects, _effects_rx) = tokio::sync::mpsc::unbounded_channel();
        let outcome = serve(server, &core, &mut commands, &effects)
            .await
            .expect("a closed peer is not an I/O error");
        assert_eq!(outcome, ServeOutcome::ConnectionLost);
    }

    #[tokio::test]
    async fn closed_command_channel_is_a_shutdown() {
        let (_client, server) = tokio::io::duplex(4096);
        let core = std::sync::Arc::new(Mutex::new(EngineCore::new()));
        let (tx, mut commands) = tokio::sync::mpsc::unbounded_channel();
        let (effects, _effects_rx) = tokio::sync::mpsc::unbounded_channel();
        drop(tx);
        let outcome = serve(server, &core, &mut commands, &effects).await.unwrap();
        assert_eq!(outcome, ServeOutcome::Shutdown);
    }

    #[tokio::test]
    async fn run_reconnects_after_the_daemon_closes_the_socket() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("daemon.sock");
        let listener = tokio::net::UnixListener::bind(&socket).unwrap();
        let core = std::sync::Arc::new(Mutex::new(EngineCore::new()));
        let (commands_tx, commands) = tokio::sync::mpsc::unbounded_channel();
        let (effects, mut effects_rx) = tokio::sync::mpsc::unbounded_channel();
        let handle = tokio::spawn(run(socket, std::sync::Arc::clone(&core), commands, effects));

        // First connection: consume the greeting, then drop it like a daemon
        // that was killed.
        let (first, _) = listener.accept().await.unwrap();
        let mut lines = BufReader::new(first);
        for _ in 0..2 {
            let mut line = String::new();
            lines.read_line(&mut line).await.unwrap();
            assert!(!line.is_empty(), "expected Hello and GetState");
        }
        drop(lines);

        // The engine must reconnect instead of exiting with the daemon.
        let (second, _) = tokio::time::timeout(Duration::from_secs(3), listener.accept())
            .await
            .expect("the IPC task exited instead of reconnecting")
            .unwrap();
        drop(second);

        let notice = effects_rx.recv().await.expect("connection-loss notice");
        assert!(matches!(notice.effect, crate::Effect::Notify(_)));
        assert!(!handle.is_finished());

        // Closing the command channel still stops the task normally.
        drop(commands_tx);
        handle.await.unwrap();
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
}
