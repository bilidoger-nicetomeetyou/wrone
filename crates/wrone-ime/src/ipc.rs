//! IPC client for the wrone daemon.
//!
//! Runs on its own tokio task and never blocks a D-Bus callback (F-04). The
//! channel from the engine object is unbounded and only carries small request
//! values, so key handling stays allocation-cheap and non-blocking.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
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
    let mut lines = BufReader::new(reader).lines();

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
}
