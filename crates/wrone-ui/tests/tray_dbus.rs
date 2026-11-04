//! End-to-end D-Bus test for the tray (W-017).
//!
//! Each test starts a private `dbus-daemon`, a fake StatusNotifierWatcher, a
//! fake daemon on a private Unix socket and the real `wrone-tray` binary. The
//! test therefore exercises the same code path as a desktop session without
//! touching the user's bus or configuration.

#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::future::Future;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tempfile::TempDir;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader as TokioBufReader};
use tokio::net::UnixListener;
use tokio::sync::{broadcast, mpsc};
use wrone_foundation::contracts::{PipelineState, PlaybackState};
use wrone_foundation::ipc::{Envelope, Event, Packet, Request, Response, decode_line, encode_line};
use wrone_ui::tray::{MENU_INTERFACE, MENU_PATH, SNI_INTERFACE, SNI_PATH};
use zbus::zvariant::Value;

const WAIT: Duration = Duration::from_secs(10);

struct TestBus {
    child: Child,
    address: String,
}

impl TestBus {
    fn start() -> Self {
        let mut child = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address=1"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("dbus-daemon is required for the W-017 D-Bus test");
        let stdout = child.stdout.take().expect("dbus-daemon stdout");
        let mut address = String::new();
        BufReader::new(stdout)
            .read_line(&mut address)
            .expect("cannot read the private bus address");
        let address = address.trim().to_string();
        assert!(
            address.starts_with("unix:"),
            "unexpected bus address {address:?}"
        );
        Self { child, address }
    }

    async fn connection(&self) -> zbus::Connection {
        zbus::connection::Builder::address(self.address.as_str())
            .expect("valid private bus address")
            .build()
            .await
            .expect("cannot connect to the private bus")
    }
}

impl Drop for TestBus {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct FakeWatcher {
    items: Arc<Mutex<Vec<String>>>,
}

#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl FakeWatcher {
    async fn register_status_notifier_item(&self, service: String) -> zbus::fdo::Result<()> {
        let mut items = self.items.lock().expect("watcher items");
        if !items.contains(&service) {
            items.push(service);
        }
        Ok(())
    }

    #[zbus(property)]
    fn registered_status_notifier_items(&self) -> Vec<String> {
        self.items.lock().expect("watcher items").clone()
    }

    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn protocol_version(&self) -> i32 {
        0
    }
}

struct FakeDaemon {
    requests: Arc<Mutex<Vec<Request>>>,
    events: broadcast::Sender<Event>,
}

impl FakeDaemon {
    async fn start(runtime: &Path) -> Self {
        let dir = runtime.join("wrone");
        tokio::fs::create_dir_all(&dir).await.unwrap();
        let listener = UnixListener::bind(dir.join("daemon.sock")).unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let (events, _) = broadcast::channel(64);
        let served_requests = Arc::clone(&requests);
        let served_events = events.clone();
        tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    break;
                };
                let requests = Arc::clone(&served_requests);
                let events = served_events.clone();
                tokio::spawn(async move {
                    serve_fake_connection(stream, requests, events).await;
                });
            }
        });
        Self { requests, events }
    }

    fn requests(&self) -> Vec<Request> {
        self.requests.lock().expect("fake daemon requests").clone()
    }
}

async fn serve_fake_connection(
    stream: tokio::net::UnixStream,
    requests: Arc<Mutex<Vec<Request>>>,
    events: broadcast::Sender<Event>,
) {
    let (reader, mut writer) = stream.into_split();
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<Envelope>();
    let mut event_rx = events.subscribe();
    let writer_task = tokio::spawn(async move {
        loop {
            tokio::select! {
                envelope = out_rx.recv() => {
                    let Some(envelope) = envelope else { break };
                    if writer
                        .write_all(encode_line(&envelope).unwrap().as_bytes())
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
                event = event_rx.recv() => {
                    if let Ok(event) = event
                        && writer
                            .write_all(encode_line(&Envelope::event(event)).unwrap().as_bytes())
                            .await
                            .is_err()
                    {
                        break;
                    }
                }
            }
        }
    });

    let mut lines = TokioBufReader::new(reader).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let Ok(envelope) = decode_line(&line) else {
            continue;
        };
        let Packet::Request { id, request } = envelope.packet else {
            continue;
        };
        requests
            .lock()
            .expect("fake daemon requests")
            .push(request.clone());
        let response = match request {
            Request::GetState => Response::State {
                state: PipelineState::Idle,
                playback: PlaybackState::Idle,
            },
            _ => Response::Ok,
        };
        let _ = out_tx.send(Envelope::response(id, response));
    }
    writer_task.abort();
}

struct TrayProcess {
    child: Child,
    log_path: PathBuf,
    _runtime: TempDir,
}

impl TrayProcess {
    fn spawn(bus: &TestBus, runtime: TempDir) -> Self {
        let log_path = runtime.path().join("tray.log");
        let log = std::fs::File::create(&log_path).unwrap();
        let child = Command::new(env!("CARGO_BIN_EXE_wrone-tray"))
            .env("DBUS_SESSION_BUS_ADDRESS", &bus.address)
            .env("XDG_RUNTIME_DIR", runtime.path())
            .env("XDG_CONFIG_HOME", runtime.path().join("config"))
            .env("XDG_DATA_HOME", runtime.path().join("data"))
            .env("XDG_CACHE_HOME", runtime.path().join("cache"))
            .stdout(Stdio::null())
            .stderr(Stdio::from(log))
            .spawn()
            .expect("cannot start wrone-tray");
        Self {
            child,
            log_path,
            _runtime: runtime,
        }
    }

    fn log(&self) -> String {
        std::fs::read_to_string(&self.log_path).unwrap_or_default()
    }

    fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for TrayProcess {
    fn drop(&mut self) {
        self.stop();
    }
}

async fn wait_until<F, Fut>(mut check: F, timeout: Duration) -> bool
where
    F: FnMut() -> Fut,
    Fut: Future<Output = bool>,
{
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        if check().await {
            return true;
        }
        if tokio::time::Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn tray_registers_menu_clicks_and_status_updates() {
    let bus = TestBus::start();
    let runtime = tempfile::tempdir().unwrap();
    let watcher_items = Arc::new(Mutex::new(Vec::new()));
    let watcher_connection = zbus::connection::Builder::address(bus.address.as_str())
        .unwrap()
        .name("org.kde.StatusNotifierWatcher")
        .unwrap()
        .serve_at(
            "/StatusNotifierWatcher",
            FakeWatcher {
                items: Arc::clone(&watcher_items),
            },
        )
        .unwrap()
        .build()
        .await
        .unwrap();

    let daemon = FakeDaemon::start(runtime.path()).await;
    let mut tray = TrayProcess::spawn(&bus, runtime);

    assert!(
        wait_until(|| async { !watcher_items.lock().unwrap().is_empty() }, WAIT).await,
        "tray never registered with the fake watcher; log:\n{}",
        tray.log()
    );
    let service = watcher_items.lock().unwrap()[0].clone();
    assert!(
        service.starts_with("org.kde.StatusNotifierItem-"),
        "unexpected service name {service:?}"
    );

    let client = bus.connection().await;
    let item = zbus::Proxy::new(&client, service.clone(), SNI_PATH, SNI_INTERFACE)
        .await
        .unwrap();
    let menu = zbus::Proxy::new(&client, service.clone(), MENU_PATH, MENU_INTERFACE)
        .await
        .unwrap();

    assert!(
        wait_until(
            || async {
                daemon
                    .requests()
                    .iter()
                    .any(|request| matches!(request, Request::GetState))
            },
            WAIT
        )
        .await,
        "tray never subscribed to daemon events; log:\n{}",
        tray.log()
    );

    assert_eq!(
        item.get_property::<String>("Status").await.unwrap(),
        "Active"
    );
    assert_eq!(
        item.get_property::<String>("IconName").await.unwrap(),
        "audio-input-microphone-symbolic"
    );

    let reply = menu
        .call_method("GetLayout", &(0i32, -1i32, Vec::<String>::new()))
        .await
        .unwrap();
    let body = reply.body();
    let (revision, (root_id, root_props, children)) = body
        .deserialize::<(u32, (i32, HashMap<String, Value<'_>>, Vec<Value<'_>>))>()
        .unwrap();
    assert_eq!(revision, 1);
    assert_eq!(root_id, 0);
    assert_eq!(children.len(), 7);
    assert!(root_props.contains_key("children-display"));

    menu.call_method("Event", &(1i32, "clicked", Value::from(0i32), 0u32))
        .await
        .unwrap();
    assert!(
        wait_until(
            || async {
                daemon
                    .requests()
                    .iter()
                    .any(|request| matches!(request, Request::StartDictation { .. }))
            },
            WAIT
        )
        .await,
        "menu click did not reach the daemon; log:\n{}",
        tray.log()
    );

    daemon
        .events
        .send(Event::StateChanged {
            state: PipelineState::Listening,
        })
        .unwrap();
    assert!(
        wait_until(
            || async {
                item.get_property::<String>("IconName")
                    .await
                    .map(|icon| icon == "media-record-symbolic")
                    .unwrap_or(false)
            },
            WAIT
        )
        .await,
        "listening state did not reach the SNI item; log:\n{}",
        tray.log()
    );
    let tooltip = item
        .get_property::<(String, Vec<(i32, i32, Vec<u8>)>, String, String)>("ToolTip")
        .await
        .unwrap();
    assert_eq!(tooltip.2, "Wrone");
    assert_eq!(tooltip.3, "Listening");

    daemon
        .events
        .send(Event::StateChanged {
            state: PipelineState::Error,
        })
        .unwrap();
    assert!(
        wait_until(
            || async {
                item.get_property::<String>("Status")
                    .await
                    .map(|status| status == "NeedsAttention")
                    .unwrap_or(false)
            },
            WAIT
        )
        .await,
        "error state did not reach the SNI item; log:\n{}",
        tray.log()
    );

    tray.stop();
    drop(watcher_connection);
}

#[tokio::test(flavor = "multi_thread")]
async fn tray_degrades_without_a_watcher() {
    let bus = TestBus::start();
    let runtime = tempfile::tempdir().unwrap();
    let mut tray = TrayProcess::spawn(&bus, runtime);

    assert!(
        wait_until(
            || async {
                tray.log()
                    .contains("org.kde.StatusNotifierWatcher is not available")
            },
            WAIT
        )
        .await,
        "tray did not log the missing watcher; log:\n{}",
        tray.log()
    );
    assert!(
        tray.child.try_wait().unwrap().is_none(),
        "tray exited when the watcher was missing; log:\n{}",
        tray.log()
    );
    tray.stop();
}
