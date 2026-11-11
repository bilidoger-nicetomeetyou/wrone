//! D-Bus integration tests for focus-triggered dictation (W-034).
//!
//! Each test starts a private `dbus-daemon` so it never touches the host
//! session bus or IBus. The engine objects are exercised through their real
//! introspection and property interfaces because IBus relies on their exact
//! wire shapes.

use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::StreamExt;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use wrone_foundation::contracts::PipelineState;
use wrone_foundation::ipc::{DictationMode, Event, Request};
use wrone_ime::service;
use wrone_ime::{
    ENGINE_NAME, Effect, EngineCore, EngineEffect, IBUS_INPUT_PURPOSE_PASSWORD, MAX_CONTEXTS,
};
use zbus::Connection;
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};

const BUS_NAME: &str = "org.freedesktop.IBus.wrone";
const ENGINE_INTERFACE: &str = "org.freedesktop.IBus.Engine";
const FACTORY_INTERFACE: &str = "org.freedesktop.IBus.Factory";
const QUERY_TIMEOUT: Duration = Duration::from_secs(2);

struct TestIbus {
    current: Arc<Mutex<String>>,
}

#[zbus::interface(name = "org.freedesktop.IBus")]
impl TestIbus {
    #[zbus(name = "CurrentInputContext")]
    fn current_input_context(&self) -> ObjectPath<'static> {
        ObjectPath::try_from(self.current.lock().unwrap().as_str())
            .expect("test context is a valid object path")
            .into_owned()
    }
}

struct Harness {
    _daemon: Child,
    server: Connection,
    client: Connection,
    core: Arc<Mutex<EngineCore>>,
    commands: UnboundedReceiver<Request>,
    effects: UnboundedSender<EngineEffect>,
    current_context: Arc<Mutex<String>>,
}

impl Harness {
    async fn new() -> anyhow::Result<Self> {
        let mut daemon = Command::new("dbus-daemon")
            .args(["--session", "--print-address=1", "--nofork"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        let stdout = daemon
            .stdout
            .take()
            .ok_or_else(|| anyhow::anyhow!("dbus-daemon stdout was not piped"))?;
        let mut lines = BufReader::new(stdout).lines();
        let address = lines
            .next_line()
            .await?
            .ok_or_else(|| anyhow::anyhow!("dbus-daemon exited before printing its address"))?;

        let server = zbus::connection::Builder::address(address.as_str())?
            .build()
            .await?;
        let client = zbus::connection::Builder::address(address.as_str())?
            .build()
            .await?;
        server.request_name(BUS_NAME).await?;

        let core = Arc::new(Mutex::new(EngineCore::new()));
        let (commands_tx, commands) = unbounded_channel();
        let (effects, effects_rx) = unbounded_channel();
        service::register(&server, Arc::clone(&core), commands_tx, effects.clone()).await?;
        let current_context = Arc::new(Mutex::new(
            "/org/freedesktop/IBus/InputContext_none".to_string(),
        ));
        server
            .object_server()
            .at(
                service::IBUS_PATH,
                TestIbus {
                    current: Arc::clone(&current_context),
                },
            )
            .await?;
        tokio::spawn(service::emit_effects_on(
            effects_rx,
            server.clone(),
            Arc::clone(&core),
            BUS_NAME,
        ));

        Ok(Self {
            _daemon: daemon,
            server,
            client,
            core,
            commands,
            effects,
            current_context,
        })
    }

    async fn create_engine(&self) -> anyhow::Result<OwnedObjectPath> {
        let factory = zbus::Proxy::new_owned(
            self.client.clone(),
            BUS_NAME.to_string(),
            service::FACTORY_PATH.to_string(),
            FACTORY_INTERFACE.to_string(),
        )
        .await?;
        let reply = factory.call_method("CreateEngine", &(ENGINE_NAME,)).await?;
        Ok(reply.body().deserialize::<OwnedObjectPath>()?)
    }

    async fn engine(&self, path: &OwnedObjectPath) -> anyhow::Result<zbus::Proxy<'static>> {
        Ok(zbus::Proxy::new_owned(
            self.client.clone(),
            BUS_NAME.to_string(),
            path.to_string(),
            ENGINE_INTERFACE.to_string(),
        )
        .await?)
    }

    async fn properties(
        &self,
        path: &OwnedObjectPath,
    ) -> anyhow::Result<zbus::fdo::PropertiesProxy<'static>> {
        Ok(zbus::fdo::PropertiesProxy::builder(&self.client)
            .destination(BUS_NAME)?
            .path(path.clone())?
            .build()
            .await?)
    }

    async fn set_content_type(
        &self,
        path: &OwnedObjectPath,
        purpose: u32,
        hints: u32,
    ) -> anyhow::Result<()> {
        let properties = self.properties(path).await?;
        let interface = zbus::names::InterfaceName::try_from(ENGINE_INTERFACE)?;
        properties
            .set(interface, "ContentType", Value::from((purpose, hints)))
            .await?;
        Ok(())
    }

    async fn call(
        &self,
        path: &OwnedObjectPath,
        method: &str,
        body: &(impl serde::Serialize + zbus::zvariant::DynamicType),
    ) -> anyhow::Result<()> {
        let engine = self.engine(path).await?;
        engine.call_method(method, body).await?;
        Ok(())
    }

    async fn start_session(
        &mut self,
        path: &OwnedObjectPath,
        context: &str,
    ) -> anyhow::Result<Request> {
        *self.current_context.lock().unwrap() = context.to_string();
        self.call(path, "Enable", &()).await?;
        self.call(path, "FocusInId", &(context, "integration-test"))
            .await?;
        self.set_content_type(path, 0, 0).await?;
        let request = tokio::time::timeout(QUERY_TIMEOUT, self.commands.recv())
            .await?
            .ok_or_else(|| anyhow::anyhow!("command channel closed"))?;
        Ok(request)
    }

    fn apply_event(&self, event: Event) -> anyhow::Result<()> {
        let outcome = self
            .core
            .lock()
            .map_err(|_| anyhow::anyhow!("engine core poisoned"))?
            .apply_event(&event);
        for effect in outcome.effects {
            self.effects.send(effect)?;
        }
        Ok(())
    }
}

#[tokio::test]
async fn introspection_and_focus_id_match_the_ibus_contract() -> anyhow::Result<()> {
    let harness = Harness::new().await?;
    let first = harness.create_engine().await?;
    let second = harness.create_engine().await?;
    assert_ne!(
        first, second,
        "CreateEngine must return a unique object path per call"
    );

    let introspectable = zbus::fdo::IntrospectableProxy::builder(&harness.client)
        .destination(BUS_NAME)?
        .path(first.clone())?
        .build()
        .await?;
    let xml = introspectable.introspect().await?;

    for expected in [
        r#"<property name="ContentType" type="(uu)" access="write""#,
        r#"<property name="FocusId" type="b" access="read""#,
        r#"<property name="ActiveSurroundingText" type="b" access="read""#,
        r#"<method name="FocusInId""#,
        r#"<method name="FocusOutId""#,
    ] {
        assert!(
            xml.contains(expected),
            "engine introspection is missing {expected}:\n{xml}"
        );
    }

    let properties = harness.properties(&first).await?;
    let interface = zbus::names::InterfaceName::try_from(ENGINE_INTERFACE)?;
    let focus_id: OwnedValue = properties.get(interface.clone(), "FocusId").await?;
    let focus_id: bool = focus_id.try_into()?;
    assert!(focus_id, "FocusId must be a bare true boolean");

    let surrounding: OwnedValue = properties.get(interface, "ActiveSurroundingText").await?;
    let surrounding: bool = surrounding.try_into()?;
    assert!(
        !surrounding,
        "ActiveSurroundingText must stay readable but false"
    );

    let _ = &harness.server;
    Ok(())
}

#[tokio::test]
async fn password_context_never_starts_and_its_cache_survives_focus_out() -> anyhow::Result<()> {
    let mut harness = Harness::new().await?;
    let path = harness.create_engine().await?;
    harness.call(&path, "Enable", &()).await?;

    // Context 1 is a password field. It must not start dictation.
    harness
        .call(
            &path,
            "FocusInId",
            &("/org/freedesktop/IBus/InputContext_pw", "client"),
        )
        .await?;
    harness
        .set_content_type(&path, IBUS_INPUT_PURPOSE_PASSWORD, 0)
        .await?;
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert!(
        harness.commands.try_recv().is_err(),
        "a password context must never start dictation"
    );

    // Context 2 is a normal editor and does start.
    harness
        .call(
            &path,
            "FocusOutId",
            &("/org/freedesktop/IBus/InputContext_pw",),
        )
        .await?;
    let request = harness
        .start_session(&path, "/org/freedesktop/IBus/InputContext_editor")
        .await?;
    assert_eq!(
        request,
        Request::StartDictation {
            mode: DictationMode::Focus
        }
    );

    // Focus loss cancels the active dictation.
    harness
        .call(
            &path,
            "FocusOutId",
            &("/org/freedesktop/IBus/InputContext_editor",),
        )
        .await?;
    assert_eq!(
        tokio::time::timeout(QUERY_TIMEOUT, harness.commands.recv()).await?,
        Some(Request::Cancel)
    );

    // IBus does not resend an unchanged ContentType. Returning to the cached
    // password context must therefore stay excluded.
    harness
        .call(
            &path,
            "FocusInId",
            &("/org/freedesktop/IBus/InputContext_pw", "client"),
        )
        .await?;
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert!(
        harness.commands.try_recv().is_err(),
        "the cached password ContentType must survive FocusOut"
    );

    // The IBus engine proxy caches ContentType by value, not per input
    // context. A second password context with the same value therefore gets no
    // fresh Properties.Set; it must inherit the engine's last value instead of
    // defaulting to FREE_FORM.
    harness
        .set_content_type(&path, IBUS_INPUT_PURPOSE_PASSWORD, 0)
        .await?;
    harness
        .call(
            &path,
            "FocusOutId",
            &("/org/freedesktop/IBus/InputContext_pw",),
        )
        .await?;
    harness
        .call(
            &path,
            "FocusInId",
            &("/org/freedesktop/IBus/InputContext_pw2", "client"),
        )
        .await?;
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert!(
        harness.commands.try_recv().is_err(),
        "an unseen password context must inherit the engine's last ContentType"
    );

    // Returning to the editor resumes dictation from its cached value.
    harness
        .call(
            &path,
            "FocusOutId",
            &("/org/freedesktop/IBus/InputContext_pw2",),
        )
        .await?;
    harness
        .call(
            &path,
            "FocusInId",
            &("/org/freedesktop/IBus/InputContext_editor", "client"),
        )
        .await?;
    let request = tokio::time::timeout(QUERY_TIMEOUT, harness.commands.recv())
        .await?
        .expect("editor focus should start dictation");
    assert_eq!(
        request,
        Request::StartDictation {
            mode: DictationMode::Focus
        }
    );

    Ok(())
}

#[tokio::test]
async fn id_less_focus_is_upgraded_without_cancel_or_restart() -> anyhow::Result<()> {
    let mut harness = Harness::new().await?;
    let path = harness.create_engine().await?;
    harness.call(&path, "Enable", &()).await?;

    // Older IBus sends FocusIn first and FocusInId after the delayed FocusId
    // property read. The second call must upgrade the same focus in place.
    harness.call(&path, "FocusIn", &()).await?;
    harness
        .call(
            &path,
            "FocusInId",
            &("/org/freedesktop/IBus/InputContext_upgrade", "client"),
        )
        .await?;
    harness.set_content_type(&path, 0, 0).await?;

    let request = tokio::time::timeout(QUERY_TIMEOUT, harness.commands.recv())
        .await?
        .expect("upgraded focus should start dictation");
    assert_eq!(
        request,
        Request::StartDictation {
            mode: DictationMode::Focus
        }
    );

    // Crossing the grace deadline must not produce a second start or cancel.
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert!(
        harness.commands.try_recv().is_err(),
        "the synthetic-id upgrade must not restart or cancel the session"
    );

    Ok(())
}

#[tokio::test]
async fn preedit_signals_follow_the_focus_epoch_and_stale_commits_are_dropped() -> anyhow::Result<()>
{
    let mut harness = Harness::new().await?;
    let path = harness.create_engine().await?;
    let request = harness
        .start_session(&path, "/org/freedesktop/IBus/InputContext_effects")
        .await?;
    assert!(matches!(request, Request::StartDictation { .. }));

    let engine = harness.engine(&path).await?;
    let mut signals = engine.receive_signal("UpdatePreeditText").await?;

    harness.apply_event(Event::StateChanged {
        state: PipelineState::Listening,
    })?;
    harness.apply_event(Event::PartialText {
        text: "你好".into(),
    })?;
    let signal = tokio::time::timeout(QUERY_TIMEOUT, signals.next())
        .await?
        .expect("preedit signal should arrive");
    assert_eq!(
        signal.header().member().map(|name| name.as_str()),
        Some("UpdatePreeditText")
    );

    // A commit effect queued for the old focus epoch must not reach the next
    // application, even when the next context is on the same engine object.
    let old_epoch = harness
        .core
        .lock()
        .map_err(|_| anyhow::anyhow!("engine core poisoned"))?
        .focus_epoch();
    harness
        .call(
            &path,
            "FocusOutId",
            &("/org/freedesktop/IBus/InputContext_effects",),
        )
        .await?;
    let cancel = tokio::time::timeout(QUERY_TIMEOUT, harness.commands.recv())
        .await?
        .ok_or_else(|| anyhow::anyhow!("command channel closed"))?;
    assert_eq!(cancel, Request::Cancel);
    harness.apply_event(Event::StateChanged {
        state: PipelineState::Idle,
    })?;
    let request = harness
        .start_session(&path, "/org/freedesktop/IBus/InputContext_other")
        .await?;
    assert!(matches!(request, Request::StartDictation { .. }));
    assert!(
        !harness
            .core
            .lock()
            .map_err(|_| anyhow::anyhow!("engine core poisoned"))?
            .effect_is_current(
                Some(path.as_str()),
                old_epoch,
                &Effect::CommitText("stale".into()),
            ),
        "the old epoch must be stale after refocusing the same engine"
    );

    harness.effects.send(EngineEffect {
        target: Some(path.to_string()),
        epoch: old_epoch,
        effect: Effect::CommitText("stale".into()),
    })?;
    let stale = tokio::time::timeout(Duration::from_millis(300), signals.next()).await;
    assert!(
        stale.is_err(),
        "a commit from a previous focus epoch must be filtered out"
    );

    Ok(())
}

#[tokio::test]
async fn commit_requires_the_daemon_to_confirm_the_focused_context() -> anyhow::Result<()> {
    let mut harness = Harness::new().await?;
    let path = harness.create_engine().await?;
    let context = "/org/freedesktop/IBus/InputContext_commit";
    let request = harness.start_session(&path, context).await?;
    assert!(matches!(request, Request::StartDictation { .. }));

    let engine = harness.engine(&path).await?;
    let mut signals = engine.receive_signal("CommitText").await?;
    harness.apply_event(Event::StateChanged {
        state: PipelineState::Listening,
    })?;
    harness.apply_event(Event::FinalText {
        text: "你好".into(),
        used_llm: false,
    })?;
    let signal = tokio::time::timeout(QUERY_TIMEOUT, signals.next())
        .await?
        .expect("a commit with a confirmed context must be emitted");
    assert_eq!(
        signal.header().member().map(|name| name.as_str()),
        Some("CommitText")
    );

    // The daemon now reports another context: the guard must drop the commit
    // instead of injecting text into the new application.
    *harness.current_context.lock().unwrap() =
        "/org/freedesktop/IBus/InputContext_other".to_string();
    let epoch = harness
        .core
        .lock()
        .map_err(|_| anyhow::anyhow!("engine core poisoned"))?
        .focus_epoch();
    harness.effects.send(EngineEffect {
        target: Some(path.to_string()),
        epoch,
        effect: Effect::CommitText("blocked".into()),
    })?;
    let stale = tokio::time::timeout(Duration::from_millis(300), signals.next()).await;
    assert!(
        stale.is_err(),
        "a commit must not cross into an unconfirmed input context"
    );

    Ok(())
}

#[tokio::test]
async fn context_capacity_is_enforced_across_engine_objects() -> anyhow::Result<()> {
    let mut harness = Harness::new().await?;
    let path = harness.create_engine().await?;
    harness.call(&path, "Enable", &()).await?;

    for index in 0..=MAX_CONTEXTS {
        let context = format!("/org/freedesktop/IBus/InputContext_many_{index}");
        harness
            .call(&path, "FocusInId", &(context.as_str(), "client"))
            .await?;
        harness
            .call(&path, "FocusOutId", &(context.as_str(),))
            .await?;
    }
    assert!(harness.core.lock().unwrap().context_capacity_exceeded());

    // The overflow context must fail closed rather than start unclassified.
    harness
        .call(
            &path,
            "FocusInId",
            &("/org/freedesktop/IBus/InputContext_many_overflow", "client"),
        )
        .await?;
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert!(
        harness.commands.try_recv().is_err(),
        "context overflow must not start dictation"
    );

    let _ = &harness.server;
    Ok(())
}
