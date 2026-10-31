use std::collections::HashMap;
use std::time::Duration;

use async_trait::async_trait;
use futures::StreamExt;
use tokio::sync::{mpsc, watch};
use wrone_foundation::config::HotkeyConfig;
use wrone_foundation::contracts::PipelineState;
use wrone_foundation::{Result, WroneError};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};
use zbus::{Connection, proxy};

use crate::ibus_control::{ENGINE_NAME, ENGINE_SWITCH_TIMEOUT, IbusEngineControl, activate_engine};
use crate::pipeline::Pipeline;

/// How long to wait for a portal Request to complete (CreateSession /
/// BindShortcuts). This is a portal round trip, not the engine confirmation
/// budget.
pub const PORTAL_REQUEST_TIMEOUT: Duration = Duration::from_secs(5);

pub const PORTAL_DESTINATION: &str = "org.freedesktop.portal.Desktop";
pub const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";

/// The three global shortcuts registered with the XDG portal (W-003).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shortcut {
    pub id: &'static str,
    pub description: &'static str,
    pub preferred_trigger: String,
}

impl Shortcut {
    pub fn toggle_dictation(trigger: impl Into<String>) -> Self {
        Self {
            id: "toggle_dictation",
            description: "Start or stop Wrone dictation",
            preferred_trigger: normalize_trigger(&trigger.into()),
        }
    }

    pub fn speak_selection(trigger: impl Into<String>) -> Self {
        Self {
            id: "speak_selection",
            description: "Read the current selection aloud",
            preferred_trigger: normalize_trigger(&trigger.into()),
        }
    }

    pub fn stop_speaking(trigger: impl Into<String>) -> Self {
        Self {
            id: "stop_speaking",
            description: "Stop Wrone playback",
            preferred_trigger: normalize_trigger(&trigger.into()),
        }
    }
}

/// Normalize the project's `Ctrl+Alt+Space` spelling to the XDG shortcuts
/// accelerator spelling (`CTRL+ALT+space`).
pub fn normalize_trigger(raw: &str) -> String {
    raw.split('+')
        .map(|part| match part.trim().to_ascii_lowercase().as_str() {
            "ctrl" | "control" => "CTRL".to_string(),
            "alt" => "ALT".to_string(),
            "shift" => "SHIFT".to_string(),
            "super" | "meta" | "win" | "logo" => "LOGO".to_string(),
            other => other.to_string(),
        })
        .collect::<Vec<_>>()
        .join("+")
}

pub fn shortcuts_from_config(hotkeys: &HotkeyConfig) -> Vec<Shortcut> {
    vec![
        Shortcut::toggle_dictation(&hotkeys.toggle_dictation),
        Shortcut::speak_selection(&hotkeys.speak_selection),
        Shortcut::stop_speaking(&hotkeys.stop_speaking),
    ]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutAction {
    ToggleDictation,
    SpeakSelection,
    StopSpeaking,
}

impl ShortcutAction {
    pub fn id(self) -> &'static str {
        match self {
            Self::ToggleDictation => "toggle_dictation",
            Self::SpeakSelection => "speak_selection",
            Self::StopSpeaking => "stop_speaking",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "toggle_dictation" => Some(Self::ToggleDictation),
            "speak_selection" => Some(Self::SpeakSelection),
            "stop_speaking" => Some(Self::StopSpeaking),
            _ => None,
        }
    }
}

/// A live portal session. Implementations block on activation delivery and
/// must be safe to poll from the daemon's async runtime.
#[async_trait]
pub trait PortalSession: Send {
    async fn next_activation(&mut self) -> Result<ShortcutAction>;
}

/// Factory for portal sessions. Tests inject a fake; production uses
/// [`ZbusPortal`].
#[async_trait]
pub trait GlobalShortcutsPortal: Send + Sync {
    async fn open(&self, shortcuts: &[Shortcut]) -> Result<Box<dyn PortalSession>>;
}

/// Desktop notification boundary (implemented with `notify-send`; no D-Bus
/// development headers required).
pub trait Notifier: Send + Sync {
    fn notify(&self, summary: &str, body: &str);
}

pub struct CommandNotifier;

impl Notifier for CommandNotifier {
    fn notify(&self, summary: &str, body: &str) {
        match std::process::Command::new("notify-send")
            .arg("--app-name=wrone")
            .arg("--urgency=normal")
            .arg(summary)
            .arg(body)
            .status()
        {
            Ok(status) if status.success() => {}
            Ok(status) => tracing::warn!(%status, "notify-send exited unsuccessfully"),
            Err(err) => tracing::warn!(error = %err, "cannot run notify-send"),
        }
    }
}

pub struct NullNotifier;

impl Notifier for NullNotifier {
    fn notify(&self, _summary: &str, _body: &str) {}
}

/// Wires portal activations to the pipeline. Engine activation is a hard gate
/// before any dictation starts (F-11).
pub struct HotkeyService<'a> {
    pub portal: &'a dyn GlobalShortcutsPortal,
    pub engine: &'a dyn IbusEngineControl,
    pub pipeline: &'a Pipeline,
    pub notifier: &'a dyn Notifier,
}

impl HotkeyService<'_> {
    pub async fn run(
        &self,
        shortcuts: &[Shortcut],
        mut shutdown: watch::Receiver<bool>,
    ) -> Result<()> {
        let mut session = self.portal.open(shortcuts).await?;
        loop {
            tokio::select! {
                changed = shutdown.changed() => {
                    if changed.is_ok() {
                        break;
                    }
                }
                activation = session.next_activation() => {
                    match activation {
                        Ok(action) => {
                            tracing::info!(?action, "global shortcut activated");
                            if let Err(err) = self.handle(action).await {
                                tracing::warn!(error = %err, "global shortcut action failed");
                            }
                        }
                        Err(err) => {
                            tracing::warn!(error = %err, "portal session ended");
                            break;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    pub async fn handle(&self, action: ShortcutAction) -> Result<()> {
        match action {
            ShortcutAction::ToggleDictation => self.toggle_dictation().await,
            ShortcutAction::StopSpeaking => self.pipeline.stop_speaking(),
            ShortcutAction::SpeakSelection => {
                let err = WroneError::Unsupported(
                    "reading the selection requires selection capture (W-017)".into(),
                );
                self.notify_error(&err);
                Err(err)
            }
        }
    }

    async fn toggle_dictation(&self) -> Result<()> {
        if let Err(err) = activate_engine(self.engine, ENGINE_NAME, ENGINE_SWITCH_TIMEOUT).await {
            self.notify_error(&err);
            return Err(err);
        }

        if self.pipeline.state() == PipelineState::Listening {
            self.pipeline.finish_listening()
        } else {
            self.pipeline.begin_dictation()
        }
    }

    fn notify_error(&self, err: &WroneError) {
        self.pipeline.report_error(err.to_string());
        self.notifier.notify("Wrone", &err.to_string());
    }
}

// ---------------------------------------------------------------------------
// Real XDG portal client
// ---------------------------------------------------------------------------

#[proxy(
    interface = "org.freedesktop.portal.GlobalShortcuts",
    default_service = "org.freedesktop.portal.Desktop",
    default_path = "/org/freedesktop/portal/desktop"
)]
trait GlobalShortcuts {
    fn create_session(
        &self,
        options: HashMap<String, Value<'static>>,
    ) -> zbus::Result<OwnedObjectPath>;

    fn bind_shortcuts(
        &self,
        session_handle: OwnedObjectPath,
        shortcuts: Vec<(String, HashMap<String, Value<'static>>)>,
        parent_window: &str,
        options: HashMap<String, Value<'static>>,
    ) -> zbus::Result<OwnedObjectPath>;

    #[zbus(signal)]
    fn activated(
        &self,
        session_handle: OwnedObjectPath,
        shortcut_id: String,
        timestamp: u64,
        options: HashMap<String, OwnedValue>,
    ) -> zbus::Result<()>;
}

#[proxy(interface = "org.freedesktop.portal.Request")]
trait Request {
    #[zbus(signal)]
    fn response(&self, response: u32, results: HashMap<String, OwnedValue>) -> zbus::Result<()>;
}

pub struct ZbusPortal {
    request_timeout: Duration,
}

impl ZbusPortal {
    pub fn new() -> Self {
        Self {
            request_timeout: PORTAL_REQUEST_TIMEOUT,
        }
    }

    pub fn with_timeout(timeout: Duration) -> Self {
        Self {
            request_timeout: timeout,
        }
    }
}

impl Default for ZbusPortal {
    fn default() -> Self {
        Self::new()
    }
}

struct ZbusPortalSession {
    /// Kept alive so the portal can emit `Activated` for the session.
    _connection: Connection,
    _session_handle: OwnedObjectPath,
    actions: mpsc::UnboundedReceiver<ShortcutAction>,
}

#[async_trait]
impl PortalSession for ZbusPortalSession {
    async fn next_activation(&mut self) -> Result<ShortcutAction> {
        self.actions
            .recv()
            .await
            .ok_or_else(|| WroneError::Ipc("portal activation stream closed".into()))
    }
}

#[async_trait]
impl GlobalShortcutsPortal for ZbusPortal {
    async fn open(&self, shortcuts: &[Shortcut]) -> Result<Box<dyn PortalSession>> {
        let connection = Connection::session().await.map_err(|err| {
            WroneError::PortalUnavailable(format!("cannot connect to the session bus: {err}"))
        })?;
        let proxy = GlobalShortcutsProxy::new(&connection)
            .await
            .map_err(|err| {
                WroneError::PortalUnavailable(format!(
                    "org.freedesktop.portal.GlobalShortcuts is unavailable: {err}"
                ))
            })?;

        let token = uuid::Uuid::new_v4().simple().to_string();
        let handle_token = format!("wrone_{token}");
        let mut options = HashMap::new();
        options.insert(
            "handle_token".to_string(),
            Value::from(handle_token.clone()),
        );
        options.insert(
            "session_handle_token".to_string(),
            Value::from(format!("wrone_session_{token}")),
        );

        let handle_token = format!("wrone_{token}");
        let results = portal_request(&connection, &handle_token, self.request_timeout, || {
            proxy.create_session(options)
        })
        .await
        .map_err(|err| match err {
            WroneError::Ipc(message) if message.contains("CreateSession") => {
                WroneError::PortalUnavailable(message)
            }
            other => other,
        })?;
        let session_handle = session_handle_from_results(&results)?;

        // Subscribe before binding so an activation cannot be lost between the
        // BindShortcuts reply and the first poll.
        let mut activations = proxy
            .receive_activated()
            .await
            .map_err(|err| WroneError::Ipc(format!("cannot subscribe to Activated: {err}")))?;

        let entries = shortcuts
            .iter()
            .map(|shortcut| {
                let mut options = HashMap::new();
                options.insert(
                    "description".to_string(),
                    Value::from(shortcut.description.to_string()),
                );
                options.insert(
                    "preferred_trigger".to_string(),
                    Value::from(shortcut.preferred_trigger.clone()),
                );
                (shortcut.id.to_string(), options)
            })
            .collect::<Vec<_>>();

        let bind_token = format!("wrone_bind_{token}");
        let mut bind_options = HashMap::new();
        bind_options.insert("handle_token".to_string(), Value::from(bind_token.clone()));
        portal_request(&connection, &bind_token, self.request_timeout, || {
            proxy.bind_shortcuts(session_handle.clone(), entries, "", bind_options)
        })
        .await?;

        let (tx, rx) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Some(signal) = activations.next().await {
                match signal.args() {
                    Ok(args) => match ShortcutAction::from_id(&args.shortcut_id) {
                        Some(action) => {
                            if tx.send(action).is_err() {
                                break;
                            }
                        }
                        None => {
                            tracing::warn!(shortcut = %args.shortcut_id, "unknown portal shortcut");
                        }
                    },
                    Err(err) => tracing::warn!(error = %err, "cannot parse Activated signal"),
                }
            }
        });

        Ok(Box::new(ZbusPortalSession {
            _connection: connection,
            _session_handle: session_handle,
            actions: rx,
        }))
    }
}

/// The portal returns `session_handle` as a string (`s`) inside the results
/// dictionary, not as an object path (`o`).
fn session_handle_from_results(results: &HashMap<String, OwnedValue>) -> Result<OwnedObjectPath> {
    let value = results
        .get("session_handle")
        .ok_or_else(|| WroneError::Ipc("portal CreateSession returned no session_handle".into()))?
        .try_clone()
        .map_err(|err| WroneError::Ipc(format!("cannot copy session_handle: {err}")))?;
    let text: String = value
        .try_into()
        .map_err(|err| WroneError::Ipc(format!("portal session_handle is not a string: {err}")))?;
    OwnedObjectPath::try_from(text.as_str())
        .map_err(|err| WroneError::Ipc(format!("invalid portal session_handle: {err}")))
}

/// The portal derives a request object path from the caller's unique name and
/// `handle_token`, which lets us subscribe to `Response` *before* invoking the
/// method and avoids losing a fast reply.
fn request_path(connection: &Connection, handle_token: &str) -> Result<String> {
    let unique = connection
        .unique_name()
        .ok_or_else(|| WroneError::Ipc("portal connection has no unique name".into()))?;
    let sender = unique.as_str().trim_start_matches(':').replace('.', "_");
    Ok(format!("{PORTAL_PATH}/request/{sender}/{handle_token}"))
}

async fn portal_request<F, Fut>(
    connection: &Connection,
    handle_token: &str,
    timeout: Duration,
    invoke: F,
) -> Result<HashMap<String, OwnedValue>>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = zbus::Result<OwnedObjectPath>>,
{
    let path = request_path(connection, handle_token)?;
    let request = RequestProxy::builder(connection)
        .destination(PORTAL_DESTINATION)
        .map_err(|err| WroneError::Ipc(format!("invalid portal destination: {err}")))?
        .path(path.as_str())
        .map_err(|err| WroneError::Ipc(format!("invalid portal request path: {err}")))?
        .build()
        .await
        .map_err(|err| WroneError::Ipc(format!("cannot watch portal request: {err}")))?;
    let mut responses = request
        .receive_response()
        .await
        .map_err(|err| WroneError::Ipc(format!("cannot subscribe to portal Response: {err}")))?;

    let returned = invoke()
        .await
        .map_err(|err| WroneError::Ipc(format!("portal request failed: {err}")))?;
    if returned.as_str() != path {
        return Err(WroneError::Ipc(format!(
            "portal returned unexpected request handle {} (expected {path})",
            returned.as_str()
        )));
    }

    let signal = tokio::time::timeout(timeout, responses.next())
        .await
        .map_err(|_| {
            WroneError::Timeout(format!(
                "portal request {path} did not finish within {} ms",
                timeout.as_millis()
            ))
        })?
        .ok_or_else(|| WroneError::Ipc("portal request stream closed".into()))?;

    let args = signal
        .args()
        .map_err(|err| WroneError::Ipc(format!("cannot parse portal Response: {err}")))?;
    if args.response != 0 {
        return Err(WroneError::Ipc(format!(
            "portal request {path} failed with response {}",
            args.response
        )));
    }
    Ok(args.results)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PipelineDeps;
    use crate::ibus_control::tests::FakeIbus;
    use parking_lot::Mutex;
    use std::collections::VecDeque;
    use std::sync::Arc;
    use wrone_asr::mock::MockAsr;
    use wrone_audio::NullSink;
    use wrone_foundation::config::WroneConfig;
    use wrone_foundation::contracts::PipelineState;
    use wrone_llm::mock::MockRewriter;
    use wrone_tts::mock::MockTts;

    #[derive(Default)]
    struct FakePortal {
        registered: Mutex<Vec<Shortcut>>,
        queue: Arc<Mutex<VecDeque<ShortcutAction>>>,
    }

    struct FakeSession {
        queue: Arc<Mutex<VecDeque<ShortcutAction>>>,
    }

    #[async_trait]
    impl PortalSession for FakeSession {
        async fn next_activation(&mut self) -> Result<ShortcutAction> {
            self.queue
                .lock()
                .pop_front()
                .ok_or_else(|| WroneError::Cancelled("no queued activation".into()))
        }
    }

    #[async_trait]
    impl GlobalShortcutsPortal for FakePortal {
        async fn open(&self, shortcuts: &[Shortcut]) -> Result<Box<dyn PortalSession>> {
            *self.registered.lock() = shortcuts.to_vec();
            Ok(Box::new(FakeSession {
                queue: Arc::clone(&self.queue),
            }))
        }
    }

    #[derive(Default)]
    struct RecordingNotifier {
        messages: Mutex<Vec<String>>,
    }

    impl Notifier for RecordingNotifier {
        fn notify(&self, summary: &str, body: &str) {
            self.messages.lock().push(format!("{summary}: {body}"));
        }
    }

    fn pipeline() -> Pipeline {
        Pipeline::new(
            WroneConfig::default(),
            PipelineDeps {
                asr: Arc::new(MockAsr::new("你好世界", "你好")),
                rewriter: Arc::new(MockRewriter::success("你好，世界。")),
                tts: Arc::new(MockTts::new()),
                sink: Arc::new(NullSink),
                finalizer: None,
            },
        )
    }

    fn service<'a>(
        portal: &'a dyn GlobalShortcutsPortal,
        engine: &'a FakeIbus,
        pipeline: &'a Pipeline,
        notifier: &'a RecordingNotifier,
    ) -> HotkeyService<'a> {
        HotkeyService {
            portal,
            engine,
            pipeline,
            notifier,
        }
    }

    #[test]
    fn trigger_normalization_matches_xdg_spelling() {
        assert_eq!(normalize_trigger("Ctrl+Alt+Space"), "CTRL+ALT+space");
        assert_eq!(normalize_trigger("super+shift+r"), "LOGO+SHIFT+r");
        assert_eq!(normalize_trigger("Escape"), "escape");
    }

    #[test]
    fn shortcuts_come_from_config_and_cover_all_actions() {
        let hotkeys = HotkeyConfig::default();
        let shortcuts = shortcuts_from_config(&hotkeys);
        assert_eq!(shortcuts.len(), 3);
        let ids = shortcuts
            .iter()
            .map(|shortcut| shortcut.id)
            .collect::<Vec<_>>();
        assert_eq!(
            ids,
            vec!["toggle_dictation", "speak_selection", "stop_speaking"]
        );
        assert_eq!(shortcuts[0].preferred_trigger, "CTRL+ALT+space");
    }

    #[tokio::test]
    async fn portal_registers_and_maps_all_three_shortcuts() {
        let portal = FakePortal::default();
        portal.queue.lock().extend([
            ShortcutAction::ToggleDictation,
            ShortcutAction::SpeakSelection,
            ShortcutAction::StopSpeaking,
        ]);

        let shortcuts = shortcuts_from_config(&HotkeyConfig::default());
        let mut session = portal.open(&shortcuts).await.unwrap();
        assert_eq!(portal.registered.lock().len(), 3);

        assert_eq!(
            session.next_activation().await.unwrap(),
            ShortcutAction::ToggleDictation
        );
        assert_eq!(
            session.next_activation().await.unwrap(),
            ShortcutAction::SpeakSelection
        );
        assert_eq!(
            session.next_activation().await.unwrap(),
            ShortcutAction::StopSpeaking
        );
        assert!(session.next_activation().await.is_err());
    }

    #[tokio::test]
    async fn shortcut_ids_round_trip() {
        for action in [
            ShortcutAction::ToggleDictation,
            ShortcutAction::SpeakSelection,
            ShortcutAction::StopSpeaking,
        ] {
            assert_eq!(ShortcutAction::from_id(action.id()), Some(action));
        }
        assert_eq!(ShortcutAction::from_id("unknown"), None);
    }

    #[tokio::test]
    async fn live_portal_create_session_when_configured() {
        if std::env::var("WRONE_LIVE_PORTAL").ok().as_deref() != Some("1") {
            return;
        }
        let connection = Connection::session().await.unwrap();
        let proxy = GlobalShortcutsProxy::new(&connection).await.unwrap();
        let token = uuid::Uuid::new_v4().simple().to_string();
        let handle_token = format!("wrone_probe_{token}");
        let options = HashMap::from([
            (
                "handle_token".to_string(),
                Value::from(handle_token.clone()),
            ),
            (
                "session_handle_token".to_string(),
                Value::from(format!("wrone_probe_session_{token}")),
            ),
        ]);
        let results = portal_request(&connection, &handle_token, Duration::from_secs(5), || {
            proxy.create_session(options)
        })
        .await
        .unwrap();
        let session_handle = session_handle_from_results(&results).unwrap();
        assert!(!session_handle.as_str().is_empty());
        println!("portal session: {}", session_handle.as_str());

        let session = zbus::Proxy::new(
            &connection,
            PORTAL_DESTINATION,
            session_handle,
            "org.freedesktop.portal.Session",
        )
        .await
        .unwrap();
        session.call::<_, _, ()>("Close", &()).await.unwrap();
    }

    #[tokio::test]
    async fn unavailable_portal_is_a_recoverable_error() {
        struct UnavailablePortal;

        #[async_trait]
        impl GlobalShortcutsPortal for UnavailablePortal {
            async fn open(&self, _shortcuts: &[Shortcut]) -> Result<Box<dyn PortalSession>> {
                Err(WroneError::PortalUnavailable(
                    "org.freedesktop.portal.Desktop is not running".into(),
                ))
            }
        }

        let portal = UnavailablePortal;
        let engine = FakeIbus::new("wrone", false);
        let pipeline = pipeline();
        let notifier = RecordingNotifier::default();
        let service = service(&portal, &engine, &pipeline, &notifier);
        let (_tx, rx) = tokio::sync::watch::channel(false);

        let err = service
            .run(&shortcuts_from_config(&HotkeyConfig::default()), rx)
            .await
            .unwrap_err();
        assert!(matches!(err, WroneError::PortalUnavailable(_)));
        assert_eq!(pipeline.state(), PipelineState::Idle);
    }

    #[tokio::test]
    async fn engine_switch_failure_reports_error_and_does_not_record() {
        let portal = FakePortal::default();
        let engine = FakeIbus::new("us", true);
        let pipeline = pipeline();
        let notifier = RecordingNotifier::default();
        let service = service(&portal, &engine, &pipeline, &notifier);

        let err = service
            .handle(ShortcutAction::ToggleDictation)
            .await
            .unwrap_err();
        assert!(matches!(err, WroneError::Timeout(_)));
        assert_eq!(pipeline.state(), PipelineState::Idle);
        assert_eq!(engine.set_calls(), 1);
        assert!(!notifier.messages.lock().is_empty());
    }

    #[tokio::test]
    async fn toggle_starts_and_stops_dictation_after_engine_confirmation() {
        let portal = FakePortal::default();
        let engine = FakeIbus::new("us", false);
        let pipeline = pipeline();
        let notifier = RecordingNotifier::default();
        let service = service(&portal, &engine, &pipeline, &notifier);

        service
            .handle(ShortcutAction::ToggleDictation)
            .await
            .unwrap();
        assert_eq!(pipeline.state(), PipelineState::Listening);

        service
            .handle(ShortcutAction::ToggleDictation)
            .await
            .unwrap();
        assert_eq!(pipeline.state(), PipelineState::Finalizing);
        pipeline.cancel().unwrap();
    }

    #[tokio::test]
    async fn stop_speaking_shortcut_returns_to_idle() {
        let portal = FakePortal::default();
        let engine = FakeIbus::new("wrone", false);
        let pipeline = pipeline();
        let notifier = RecordingNotifier::default();
        let service = service(&portal, &engine, &pipeline, &notifier);

        pipeline.speak_text("hello").unwrap();
        assert_eq!(pipeline.state(), PipelineState::Speaking);
        service.handle(ShortcutAction::StopSpeaking).await.unwrap();
        assert_eq!(pipeline.state(), PipelineState::Idle);
    }

    #[tokio::test]
    async fn speak_selection_is_explicitly_unsupported_until_w_017() {
        let portal = FakePortal::default();
        let engine = FakeIbus::new("wrone", false);
        let pipeline = pipeline();
        let notifier = RecordingNotifier::default();
        let service = service(&portal, &engine, &pipeline, &notifier);

        let err = service
            .handle(ShortcutAction::SpeakSelection)
            .await
            .unwrap_err();
        assert!(matches!(err, WroneError::Unsupported(_)));
        assert!(!notifier.messages.lock().is_empty());
    }
}
