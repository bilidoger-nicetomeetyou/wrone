//! IPC client for the wrone daemon.
//!
//! Runs on its own tokio task and never blocks a D-Bus callback (F-04). The
//! channel from the engine object is unbounded and only carries small request
//! values, so key handling stays allocation-cheap and non-blocking.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::net::unix::OwnedWriteHalf;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio::time::{Instant, sleep};
use uuid::Uuid;
use wrone_foundation::ipc::{Envelope, Event, Packet, Request, Response, decode_line, encode_line};
use wrone_ime::{Effect, EngineCore};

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

pub async fn run(
    socket: PathBuf,
    core: std::sync::Arc<Mutex<EngineCore>>,
    mut commands: UnboundedReceiver<Request>,
    effects: UnboundedSender<Effect>,
) {
    let mut connected_once = false;
    let mut last_notice: Option<Instant> = None;

    loop {
        match UnixStream::connect(&socket).await {
            Ok(stream) => {
                connected_once = true;
                let result = serve(stream, &core, &mut commands, &effects).await;
                match result {
                    Ok(()) => return,
                    Err(err) => {
                        tracing::warn!(error = %err, "wrone daemon connection lost");
                        let updates = core
                            .lock()
                            .map(|mut core| core.daemon_error("wrone 守护进程连接中断，正在重连…"))
                            .unwrap_or_default();
                        send_effects(&effects, updates);
                    }
                }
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

async fn serve(
    stream: UnixStream,
    core: &std::sync::Arc<Mutex<EngineCore>>,
    commands: &mut UnboundedReceiver<Request>,
    effects: &UnboundedSender<Effect>,
) -> std::io::Result<()> {
    let (reader, mut writer) = stream.into_split();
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
                None => return Ok(()),
            },
            line = lines.next_line() => match line? {
                Some(line) => handle_line(&line, core, effects),
                None => return Ok(()),
            },
        }
    }
}

async fn send_request(writer: &mut OwnedWriteHalf, request: Request) -> std::io::Result<()> {
    let envelope = Envelope::request(Uuid::new_v4(), request);
    let line = encode_line(&envelope)
        .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err.to_string()))?;
    writer.write_all(line.as_bytes()).await?;
    writer.flush().await
}

fn handle_line(line: &str, core: &Mutex<EngineCore>, effects: &UnboundedSender<Effect>) {
    let envelope = match decode_line(line) {
        Ok(envelope) => envelope,
        Err(err) => {
            tracing::warn!(error = %err, "ignoring malformed daemon packet");
            return;
        }
    };

    match envelope.packet {
        Packet::Event { event } => {
            let updates = core
                .lock()
                .map(|mut core| core.apply_event(&event))
                .unwrap_or_default();
            send_effects(effects, updates);
        }
        Packet::Response { response, .. } => match response {
            Response::Error { code, message } => {
                tracing::warn!(code, message, "daemon rejected an engine request");
                let updates = core
                    .lock()
                    .map(|mut core| core.daemon_error(format!("wrone: {message}")))
                    .unwrap_or_default();
                send_effects(effects, updates);
            }
            Response::State { state, .. } => {
                let updates = core
                    .lock()
                    .map(|mut core| core.apply_event(&Event::StateChanged { state }))
                    .unwrap_or_default();
                send_effects(effects, updates);
            }
            _ => {}
        },
        Packet::Request { .. } => {
            tracing::warn!("ignoring request packet sent to the engine");
        }
    }
}

fn send_effects(effects: &UnboundedSender<Effect>, updates: Vec<Effect>) {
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
        handle_line(&json.to_string(), &core, &tx);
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
            if let Effect::Notify(message) = effect {
                assert!(message.contains("already listening"));
                notified = true;
            }
        }
        assert!(notified, "expected a notification effect");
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
