//! D-Bus integration tests for the floating dictation bar (W-041).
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
    ENGINE_NAME, Effect, EngineCore, EngineEffect, IBUS_INPUT_PURPOSE_PASSWORD,
    IBUS_INPUT_PURPOSE_PIN, IBUS_INPUT_PURPOSE_TERMINAL, MAX_CONTEXTS,
};
use zbus::Connection;
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};

const BUS_NAME: &str = "org.freedesktop.IBus.wrone";
const ENGINE_INTERFACE: &str = "org.freedesktop.IBus.Engine";
const FACTORY_INTERFACE: &str = "org.freedesktop.IBus.Factory";
const QUERY_TIMEOUT: Duration = Duration::from_secs(2);
const IBUS_NAME: &str = "org.freedesktop.IBus";
const EDITOR_CLIENT: &str = "gtk4-im:gnome-text-editor";
const START_ROW: u32 = 0;
const CONTINUOUS_ROW: u32 = 1;

/// How the fake daemon answers the `CurrentInputContext` property read.
#[derive(Clone)]
enum ContextReply {
    Path(String),
    /// Stock IBus answers with a D-Bus error when no input context is focused.
    Error,
    /// Delay longer than the engine's commit-query budget.
    Timeout(String),
    /// Reply after `ms`, inside the budget but after a focus change.
    DelayedPath(String, u64),
}

struct TestIbus {
    reply: Arc<Mutex<ContextReply>>,
}

#[zbus::interface(name = "org.freedesktop.IBus")]
impl TestIbus {
    #[zbus(property, name = "CurrentInputContext")]
    async fn current_input_context(&self) -> zbus::fdo::Result<ObjectPath<'static>> {
        let reply = self.reply.lock().unwrap().clone();
        match reply {
            ContextReply::Path(path) => Ok(ObjectPath::try_from(path.as_str())
                .expect("test context is a valid object path")
                .into_owned()),
            ContextReply::Error => Err(zbus::fdo::Error::Failed(
                "No focused input context".to_string(),
            )),
            ContextReply::Timeout(path) => {
                tokio::time::sleep(Duration::from_millis(600)).await;
                Ok(ObjectPath::try_from(path.as_str())
                    .expect("test context is a valid object path")
                    .into_owned())
            }
            ContextReply::DelayedPath(path, ms) => {
                tokio::time::sleep(Duration::from_millis(ms)).await;
                Ok(ObjectPath::try_from(path.as_str())
                    .expect("test context is a valid object path")
                    .into_owned())
            }
        }
    }
}

struct Harness {
    _daemon: Child,
    server: Connection,
    client: Connection,
    core: Arc<Mutex<EngineCore>>,
    commands: UnboundedReceiver<Request>,
    effects: UnboundedSender<EngineEffect>,
    context_reply: Arc<Mutex<ContextReply>>,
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
        // IBus forwards a panel CandidateClicked to the focused engine from
        // the daemon connection, which owns this name.
        server.request_name(IBUS_NAME).await?;

        let core = Arc::new(Mutex::new(EngineCore::new()));
        let (commands_tx, commands) = unbounded_channel();
        let (effects, effects_rx) = unbounded_channel();
        service::register(&server, Arc::clone(&core), commands_tx, effects.clone()).await?;
        let context_reply = Arc::new(Mutex::new(ContextReply::Path(
            "/org/freedesktop/IBus/InputContext_none".to_string(),
        )));
        server
            .object_server()
            .at(
                service::IBUS_PATH,
                TestIbus {
                    reply: Arc::clone(&context_reply),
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
            context_reply,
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

    async fn focus_in(
        &self,
        path: &OwnedObjectPath,
        context: &str,
        client: &str,
    ) -> anyhow::Result<()> {
        self.call(path, "FocusInId", &(context, client)).await
    }

    async fn focus_out(&self, path: &OwnedObjectPath, context: &str) -> anyhow::Result<()> {
        self.call(path, "FocusOutId", &(context,)).await
    }

    /// Simulate an IBus panel click from the daemon connection.
    async fn click_from(
        &self,
        path: &OwnedObjectPath,
        index: u32,
        button: u32,
        state: u32,
        connection: &Connection,
    ) -> anyhow::Result<()> {
        let engine = zbus::Proxy::new_owned(
            connection.clone(),
            BUS_NAME.to_string(),
            path.to_string(),
            ENGINE_INTERFACE.to_string(),
        )
        .await?;
        engine
            .call_method("CandidateClicked", &(index, button, state))
            .await?;
        Ok(())
    }

    /// Simulate the panel's plain left-button click on a lookup-table row.
    async fn click(&self, path: &OwnedObjectPath, index: u32) -> anyhow::Result<()> {
        self.click_from(path, index, 1, 0, &self.server).await
    }

    async fn next_command(&mut self) -> anyhow::Result<Request> {
        tokio::time::timeout(QUERY_TIMEOUT, self.commands.recv())
            .await?
            .ok_or_else(|| anyhow::anyhow!("command channel closed"))
    }

    /// Focus an allowlisted app and start continuous dictation from the bar.
    async fn start_session(
        &mut self,
        path: &OwnedObjectPath,
        context: &str,
    ) -> anyhow::Result<Request> {
        *self.context_reply.lock().unwrap() = ContextReply::Path(context.to_string());
        self.call(path, "Enable", &()).await?;
        self.focus_in(path, context, EDITOR_CLIENT).await?;
        self.set_content_type(path, 0, 0).await?;
        self.click(path, CONTINUOUS_ROW).await?;
        self.click(path, START_ROW).await?;
        self.next_command().await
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

    fn is_active(&self) -> bool {
        self.core.lock().unwrap().is_active()
    }

    fn focus_epoch(&self) -> u64 {
        self.core.lock().unwrap().focus_epoch()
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
        r#"<method name="CandidateClicked""#,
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
async fn focus_shows_the_floating_bar_without_opening_the_microphone() -> anyhow::Result<()> {
    let mut harness = Harness::new().await?;
    let path = harness.create_engine().await?;
    let context = "/org/freedesktop/IBus/InputContext_focus";
    *harness.context_reply.lock().unwrap() = ContextReply::Path(context.to_string());
    harness.call(&path, "Enable", &()).await?;

    let engine = harness.engine(&path).await?;
    let mut tables = engine.receive_signal("UpdateLookupTable").await?;
    harness.focus_in(&path, context, EDITOR_CLIENT).await?;
    harness.set_content_type(&path, 0, 0).await?;

    let table = tokio::time::timeout(QUERY_TIMEOUT, tables.next())
        .await?
        .expect("focus must render the floating bar");
    assert_eq!(
        table.header().member().map(|name| name.as_str()),
        Some("UpdateLookupTable")
    );
    assert_eq!(
        table.body().signature().to_string(),
        "(vb)",
        "IBus UpdateLookupTable carries a variant plus its visibility"
    );
    let (_, visible): (OwnedValue, bool) = table.body().deserialize()?;
    assert!(visible, "the bar must be visible by default");
    assert!(harness.core.lock().unwrap().lookup_visible());
    assert!(
        harness.commands.try_recv().is_err(),
        "focus and ContentType must never open the microphone"
    );
    assert!(!harness.is_active());

    // The Start row is the primary action: a plain primary-button click
    // starts one single-shot session without checking the continuous box.
    harness.click(&path, START_ROW).await?;
    assert_eq!(
        harness.next_command().await?,
        Request::StartDictation {
            mode: DictationMode::Single,
            raw: false,
        }
    );
    harness.apply_event(Event::StateChanged {
        state: PipelineState::Listening,
    })?;
    assert!(harness.is_active());

    harness.apply_event(Event::FinalText {
        text: "你好，世界。".into(),
        used_llm: false,
    })?;
    assert!(
        !harness.is_active(),
        "one sentence ends a single-shot session"
    );
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(
        harness.commands.try_recv().is_err(),
        "single-shot must not send Stop after its automatic VAD stop"
    );
    Ok(())
}

#[tokio::test]
async fn a_click_without_a_visible_bar_is_ignored() -> anyhow::Result<()> {
    let mut harness = Harness::new().await?;
    let path = harness.create_engine().await?;
    let context = "/org/freedesktop/IBus/InputContext_hidden";
    harness.call(&path, "Enable", &()).await?;

    // Enabled but nothing is focused yet: no bar, so no click action.
    harness.click(&path, START_ROW).await?;
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(harness.commands.try_recv().is_err());
    assert!(!harness.is_active());

    harness.focus_in(&path, context, EDITOR_CLIENT).await?;
    harness.set_content_type(&path, 0, 0).await?;
    harness.focus_out(&path, context).await?;
    harness.click(&path, START_ROW).await?;
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(
        harness.commands.try_recv().is_err(),
        "focus loss must hide the bar and disable its rows"
    );
    assert!(!harness.is_active());
    Ok(())
}

#[tokio::test]
async fn clicks_from_a_non_ibus_peer_are_rejected() -> anyhow::Result<()> {
    let mut harness = Harness::new().await?;
    let path = harness.create_engine().await?;
    let context = "/org/freedesktop/IBus/InputContext_sender";
    *harness.context_reply.lock().unwrap() = ContextReply::Path(context.to_string());
    harness.call(&path, "Enable", &()).await?;
    harness.focus_in(&path, context, EDITOR_CLIENT).await?;
    harness.set_content_type(&path, 0, 0).await?;

    // A synthetic application that calls the engine directly is not the
    // IBus daemon. Reject both the checkbox and the Start row.
    harness
        .click_from(&path, CONTINUOUS_ROW, 1, 0, &harness.client)
        .await?;
    harness
        .click_from(&path, START_ROW, 1, 0, &harness.client)
        .await?;
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert!(harness.commands.try_recv().is_err());
    assert!(!harness.is_active());
    assert!(!harness.core.lock().unwrap().continuous_checked());

    // The genuine daemon-forwarded click still works and proves the rejected
    // checkbox click did not leave the checkbox checked.
    harness.click(&path, START_ROW).await?;
    assert_eq!(
        harness.next_command().await?,
        Request::StartDictation {
            mode: DictationMode::Single,
            raw: false,
        }
    );
    Ok(())
}

#[tokio::test]
async fn non_primary_or_modified_clicks_do_not_activate_the_bar() -> anyhow::Result<()> {
    let mut harness = Harness::new().await?;
    let path = harness.create_engine().await?;
    let context = "/org/freedesktop/IBus/InputContext_buttons";
    *harness.context_reply.lock().unwrap() = ContextReply::Path(context.to_string());
    harness.call(&path, "Enable", &()).await?;
    harness.focus_in(&path, context, EDITOR_CLIENT).await?;
    harness.set_content_type(&path, 0, 0).await?;

    for (button, state) in [
        (2, 0),
        (3, 0),
        (1, wrone_ime::IBUS_CONTROL_MASK),
        (1, wrone_ime::IBUS_SHIFT_MASK),
        (1, wrone_ime::IBUS_MOD1_MASK),
    ] {
        harness
            .click_from(&path, START_ROW, button, state, &harness.server)
            .await?;
        harness
            .click_from(&path, CONTINUOUS_ROW, button, state, &harness.server)
            .await?;
    }
    // Unknown rows are also ignored.
    harness.click_from(&path, 7, 1, 0, &harness.server).await?;
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert!(
        harness.commands.try_recv().is_err(),
        "middle/right/modified clicks must not start dictation"
    );
    assert!(!harness.is_active());
    assert!(!harness.core.lock().unwrap().continuous_checked());

    harness.click(&path, START_ROW).await?;
    assert_eq!(
        harness.next_command().await?,
        Request::StartDictation {
            mode: DictationMode::Single,
            raw: false,
        }
    );
    Ok(())
}

#[tokio::test]
async fn password_pin_private_and_hidden_fields_start_raw_single_only() -> anyhow::Result<()> {
    let mut harness = Harness::new().await?;
    let path = harness.create_engine().await?;
    harness.call(&path, "Enable", &()).await?;

    for (index, (purpose, hints)) in [
        (IBUS_INPUT_PURPOSE_PASSWORD, 0),
        (IBUS_INPUT_PURPOSE_PIN, 0),
        (0, wrone_ime::IBUS_INPUT_HINT_PRIVATE),
        (0, wrone_ime::IBUS_INPUT_HINT_HIDDEN_TEXT),
    ]
    .into_iter()
    .enumerate()
    {
        let context = format!("/org/freedesktop/IBus/InputContext_sensitive_{index}");
        *harness.context_reply.lock().unwrap() = ContextReply::Path(context.clone());
        harness.focus_in(&path, &context, EDITOR_CLIENT).await?;
        harness.set_content_type(&path, purpose, hints).await?;
        assert!(
            !harness.core.lock().unwrap().continuous_row_visible(),
            "continuous must be unavailable in a sensitive field"
        );

        harness.click(&path, CONTINUOUS_ROW).await?;
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert!(
            harness.commands.try_recv().is_err(),
            "the hidden checkbox must not react to clicks"
        );
        assert!(!harness.core.lock().unwrap().continuous_checked());

        harness.click(&path, START_ROW).await?;
        assert_eq!(
            harness.next_command().await?,
            Request::StartDictation {
                mode: DictationMode::Single,
                raw: true,
            },
            "purpose={purpose} hints={hints} must use raw single-shot"
        );
        harness.apply_event(Event::StateChanged {
            state: PipelineState::Listening,
        })?;
        assert!(harness.core.lock().unwrap().active_raw());

        let engine = harness.engine(&path).await?;
        let mut preedits = engine.receive_signal("UpdatePreeditText").await?;
        harness.apply_event(Event::PartialText {
            text: "秘密".into(),
        })?;
        let preedit = tokio::time::timeout(Duration::from_millis(200), preedits.next()).await;
        assert!(
            preedit.is_err(),
            "raw mode must never expose the transcript as a preedit"
        );

        let mut commits = engine.receive_signal("CommitText").await?;
        harness.apply_event(Event::FinalText {
            text: "秘密原文".into(),
            used_llm: false,
        })?;
        let commit = tokio::time::timeout(QUERY_TIMEOUT, commits.next())
            .await?
            .expect("the final raw text must commit");
        assert_eq!(
            commit.header().member().map(|name| name.as_str()),
            Some("CommitText")
        );
        assert!(!harness.is_active());
        // The daemon reports Idle after a single-shot commit; simulate it so
        // the next sensitive field can start a fresh session.
        harness.apply_event(Event::StateChanged {
            state: PipelineState::Idle,
        })?;
        harness.focus_out(&path, &context).await?;
    }
    Ok(())
}

#[tokio::test]
async fn terminals_allow_normal_single_but_hide_continuous() -> anyhow::Result<()> {
    let mut harness = Harness::new().await?;
    let path = harness.create_engine().await?;
    let context = "/org/freedesktop/IBus/InputContext_terminal";
    harness.call(&path, "Enable", &()).await?;

    // A terminal purpose keeps single-shot dictation, but the continuous
    // checkbox must disappear and refuse clicks.
    harness.focus_in(&path, context, "gtk4-im:ptyxis").await?;
    harness
        .set_content_type(&path, IBUS_INPUT_PURPOSE_TERMINAL, 0)
        .await?;
    assert!(!harness.core.lock().unwrap().continuous_row_visible());
    harness.click(&path, CONTINUOUS_ROW).await?;
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert!(harness.commands.try_recv().is_err());
    assert!(!harness.core.lock().unwrap().continuous_checked());

    harness.click(&path, START_ROW).await?;
    assert_eq!(
        harness.next_command().await?,
        Request::StartDictation {
            mode: DictationMode::Single,
            raw: false,
        },
        "a terminal is not raw; it just cannot run continuous dictation"
    );
    Ok(())
}

#[tokio::test]
async fn unlisted_apps_hide_continuous_but_allow_single_shot() -> anyhow::Result<()> {
    let mut harness = Harness::new().await?;
    let path = harness.create_engine().await?;
    harness.call(&path, "Enable", &()).await?;

    // Firefox is not in the default continuous allowlist.
    harness
        .focus_in(
            &path,
            "/org/freedesktop/IBus/InputContext_browser",
            "gtk4-im:firefox",
        )
        .await?;
    harness.set_content_type(&path, 0, 0).await?;
    assert!(!harness.core.lock().unwrap().continuous_row_visible());
    harness.click(&path, CONTINUOUS_ROW).await?;
    assert!(!harness.core.lock().unwrap().continuous_checked());
    harness.click(&path, START_ROW).await?;
    assert_eq!(
        harness.next_command().await?,
        Request::StartDictation {
            mode: DictationMode::Single,
            raw: false,
        }
    );
    harness.apply_event(Event::FinalText {
        text: "浏览器里也能用。".into(),
        used_llm: false,
    })?;
    harness
        .focus_out(&path, "/org/freedesktop/IBus/InputContext_browser")
        .await?;

    // Even an explicit allowlist entry cannot unlock a terminal identity.
    harness
        .core
        .lock()
        .unwrap()
        .set_policy(wrone_ime::ImePolicy {
            continuous_apps: vec!["ptyxis".into()],
        });
    harness
        .focus_in(
            &path,
            "/org/freedesktop/IBus/InputContext_ptyxis",
            "gtk4-im:ptyxis",
        )
        .await?;
    harness.set_content_type(&path, 0, 0).await?;
    assert!(!harness.core.lock().unwrap().continuous_row_visible());
    harness.click(&path, CONTINUOUS_ROW).await?;
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert!(harness.commands.try_recv().is_err());
    assert!(!harness.core.lock().unwrap().continuous_checked());

    harness.click(&path, START_ROW).await?;
    assert_eq!(
        harness.next_command().await?,
        Request::StartDictation {
            mode: DictationMode::Single,
            raw: false,
        }
    );
    Ok(())
}

#[tokio::test]
async fn id_less_focus_upgrade_keeps_the_bar_available() -> anyhow::Result<()> {
    let mut harness = Harness::new().await?;
    let path = harness.create_engine().await?;
    harness.call(&path, "Enable", &()).await?;

    // Older IBus sends FocusIn first and FocusInId after the delayed FocusId
    // property read. Neither may start dictation; the upgrade must keep the
    // bar usable.
    harness.call(&path, "FocusIn", &()).await?;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(harness.commands.try_recv().is_err());
    harness
        .focus_in(
            &path,
            "/org/freedesktop/IBus/InputContext_upgrade",
            EDITOR_CLIENT,
        )
        .await?;
    harness.set_content_type(&path, 0, 0).await?;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(harness.commands.try_recv().is_err());
    assert!(!harness.is_active());
    assert!(harness.core.lock().unwrap().lookup_visible());

    harness.click(&path, START_ROW).await?;
    assert_eq!(
        harness.next_command().await?,
        Request::StartDictation {
            mode: DictationMode::Single,
            raw: false,
        }
    );
    Ok(())
}

#[tokio::test]
async fn continuous_checkbox_then_start_runs_until_stop_and_resets() -> anyhow::Result<()> {
    let mut harness = Harness::new().await?;
    let path = harness.create_engine().await?;
    let context = "/org/freedesktop/IBus/InputContext_continuous";
    let request = harness.start_session(&path, context).await?;
    assert_eq!(
        request,
        Request::StartDictation {
            mode: DictationMode::Continuous,
            raw: false,
        }
    );
    harness.apply_event(Event::StateChanged {
        state: PipelineState::Listening,
    })?;
    assert!(harness.is_active());
    assert!(harness.core.lock().unwrap().continuous_checked());

    // The primary row now says Stop. A second click while the daemon drains
    // must not send another Stop.
    harness.click(&path, START_ROW).await?;
    assert_eq!(harness.next_command().await?, Request::StopDictation);
    assert!(
        harness.is_active(),
        "the last sentence still needs its final commit"
    );
    assert!(
        !harness.core.lock().unwrap().continuous_checked(),
        "the checkbox resets to off as soon as Stop is requested"
    );
    harness.click(&path, START_ROW).await?;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        harness.commands.try_recv().is_err(),
        "a repeated Stop click must be swallowed"
    );

    let engine = harness.engine(&path).await?;
    let mut commits = engine.receive_signal("CommitText").await?;
    harness.apply_event(Event::FinalText {
        text: "最后一句。".into(),
        used_llm: false,
    })?;
    let commit = tokio::time::timeout(QUERY_TIMEOUT, commits.next())
        .await?
        .expect("last sentence must commit");
    assert_eq!(
        commit.header().member().map(|name| name.as_str()),
        Some("CommitText")
    );
    assert!(harness.is_active());

    harness.apply_event(Event::StateChanged {
        state: PipelineState::Idle,
    })?;
    assert!(!harness.is_active());
    assert!(
        !harness.core.lock().unwrap().continuous_checked(),
        "the checkbox resets to off at the end of the session"
    );
    Ok(())
}

#[tokio::test]
async fn clearing_the_checkbox_stops_and_keeps_the_last_sentence() -> anyhow::Result<()> {
    let mut harness = Harness::new().await?;
    let path = harness.create_engine().await?;
    let request = harness
        .start_session(&path, "/org/freedesktop/IBus/InputContext_uncheck")
        .await?;
    assert!(matches!(request, Request::StartDictation { .. }));
    harness.apply_event(Event::StateChanged {
        state: PipelineState::Listening,
    })?;

    harness.click(&path, CONTINUOUS_ROW).await?;
    assert_eq!(harness.next_command().await?, Request::StopDictation);
    assert!(!harness.core.lock().unwrap().continuous_checked());
    assert!(harness.is_active());

    harness.apply_event(Event::FinalText {
        text: "收尾句。".into(),
        used_llm: false,
    })?;
    harness.apply_event(Event::StateChanged {
        state: PipelineState::Idle,
    })?;
    assert!(!harness.is_active());
    Ok(())
}

#[tokio::test]
async fn multi_sentence_session_commits_each_sentence_and_stays_armed() -> anyhow::Result<()> {
    let mut harness = Harness::new().await?;
    let path = harness.create_engine().await?;
    let request = harness
        .start_session(&path, "/org/freedesktop/IBus/InputContext_multi")
        .await?;
    assert!(matches!(request, Request::StartDictation { .. }));
    harness.apply_event(Event::StateChanged {
        state: PipelineState::Listening,
    })?;
    let engine = harness.engine(&path).await?;
    let mut commits = engine.receive_signal("CommitText").await?;

    for sentence in ["第一句。", "第二句。", "第三句。"] {
        harness.apply_event(Event::FinalText {
            text: sentence.into(),
            used_llm: false,
        })?;
        let commit = tokio::time::timeout(QUERY_TIMEOUT, commits.next())
            .await?
            .expect("every sentence must commit");
        assert_eq!(
            commit.header().member().map(|name| name.as_str()),
            Some("CommitText")
        );
        harness.apply_event(Event::StateChanged {
            state: PipelineState::Listening,
        })?;
        assert!(harness.is_active(), "the session must stay armed");
        assert!(
            harness.commands.try_recv().is_err(),
            "a sentence commit must not restart dictation"
        );
    }

    // Only the explicit Stop row ends the session.
    harness.click(&path, START_ROW).await?;
    assert_eq!(harness.next_command().await?, Request::StopDictation);
    harness.apply_event(Event::StateChanged {
        state: PipelineState::Idle,
    })?;
    assert!(!harness.is_active());
    Ok(())
}

#[tokio::test]
async fn focus_loss_cancels_the_continuous_session() -> anyhow::Result<()> {
    let mut harness = Harness::new().await?;
    let path = harness.create_engine().await?;
    let context = "/org/freedesktop/IBus/InputContext_focus_loss";
    let request = harness.start_session(&path, context).await?;
    assert!(matches!(request, Request::StartDictation { .. }));
    harness.apply_event(Event::StateChanged {
        state: PipelineState::Listening,
    })?;
    harness.apply_event(Event::PartialText {
        text: "还没说完".into(),
    })?;

    harness.focus_out(&path, context).await?;
    assert_eq!(harness.next_command().await?, Request::Cancel);
    assert!(!harness.is_active());

    // A late final result must not commit into the lost context.
    harness.apply_event(Event::FinalText {
        text: "不该提交".into(),
        used_llm: false,
    })?;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let engine = harness.engine(&path).await?;
    let mut commits = engine.receive_signal("CommitText").await?;
    let dropped = tokio::time::timeout(Duration::from_millis(300), commits.next()).await;
    assert!(dropped.is_err(), "a late final must not commit");
    Ok(())
}

#[tokio::test]
async fn moving_focus_to_another_context_cancels_the_session() -> anyhow::Result<()> {
    let mut harness = Harness::new().await?;
    let path = harness.create_engine().await?;
    let request = harness
        .start_session(&path, "/org/freedesktop/IBus/InputContext_old")
        .await?;
    assert!(matches!(request, Request::StartDictation { .. }));
    harness.apply_event(Event::StateChanged {
        state: PipelineState::Listening,
    })?;

    harness
        .focus_in(
            &path,
            "/org/freedesktop/IBus/InputContext_new",
            EDITOR_CLIENT,
        )
        .await?;
    assert_eq!(harness.next_command().await?, Request::Cancel);
    assert!(!harness.is_active());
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
    let old_epoch = harness.focus_epoch();
    harness
        .focus_out(&path, "/org/freedesktop/IBus/InputContext_effects")
        .await?;
    assert_eq!(harness.next_command().await?, Request::Cancel);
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
            .effect_is_current(&EngineEffect::targeted(
                Some(path.to_string()),
                old_epoch,
                Effect::CommitText("stale".into()),
            )),
        "the old epoch must be stale after refocusing the same engine"
    );

    harness.effects.send(EngineEffect::targeted(
        Some(path.to_string()),
        old_epoch,
        Effect::CommitText("stale".into()),
    ))?;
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
    *harness.context_reply.lock().unwrap() =
        ContextReply::Path("/org/freedesktop/IBus/InputContext_other".to_string());
    let epoch = harness.focus_epoch();
    harness.effects.send(EngineEffect::targeted(
        Some(path.to_string()),
        epoch,
        Effect::CommitText("blocked".into()),
    ))?;
    let stale = tokio::time::timeout(Duration::from_millis(300), signals.next()).await;
    assert!(
        stale.is_err(),
        "a commit must not cross into an unconfirmed input context"
    );

    Ok(())
}

#[tokio::test]
async fn commit_is_dropped_when_the_daemon_reports_no_focused_context() -> anyhow::Result<()> {
    let mut harness = Harness::new().await?;
    let path = harness.create_engine().await?;
    let context = "/org/freedesktop/IBus/InputContext_nofocus";
    let request = harness.start_session(&path, context).await?;
    assert!(matches!(request, Request::StartDictation { .. }));
    let engine = harness.engine(&path).await?;
    let mut signals = engine.receive_signal("CommitText").await?;

    // The engine still believes A is focused while the daemon has already
    // forgotten it; fail closed instead of guessing.
    *harness.context_reply.lock().unwrap() = ContextReply::Error;
    let epoch = harness.focus_epoch();
    harness.effects.send(EngineEffect::targeted(
        Some(path.to_string()),
        epoch,
        Effect::CommitText("blocked".into()),
    ))?;
    let dropped = tokio::time::timeout(Duration::from_millis(300), signals.next()).await;
    assert!(
        dropped.is_err(),
        "a commit must not be sent when the daemon reports no focused context"
    );

    Ok(())
}

#[tokio::test]
async fn commit_is_dropped_when_the_context_query_times_out() -> anyhow::Result<()> {
    let mut harness = Harness::new().await?;
    let path = harness.create_engine().await?;
    let context = "/org/freedesktop/IBus/InputContext_slow";
    let request = harness.start_session(&path, context).await?;
    assert!(matches!(request, Request::StartDictation { .. }));
    let engine = harness.engine(&path).await?;
    let mut signals = engine.receive_signal("CommitText").await?;

    // 600 ms reply vs the 250 ms query budget: the engine must give up and
    // drop the commit rather than block until the daemon answers.
    *harness.context_reply.lock().unwrap() = ContextReply::Timeout(context.to_string());
    let epoch = harness.focus_epoch();
    harness.effects.send(EngineEffect::targeted(
        Some(path.to_string()),
        epoch,
        Effect::CommitText("blocked".into()),
    ))?;
    let dropped = tokio::time::timeout(Duration::from_millis(500), signals.next()).await;
    assert!(
        dropped.is_err(),
        "a commit must be dropped when the context query exceeds its budget"
    );

    Ok(())
}

#[tokio::test]
async fn commit_is_dropped_when_focus_changes_during_the_context_query() -> anyhow::Result<()> {
    let mut harness = Harness::new().await?;
    let path = harness.create_engine().await?;
    let context = "/org/freedesktop/IBus/InputContext_inflight";
    let request = harness.start_session(&path, context).await?;
    assert!(matches!(request, Request::StartDictation { .. }));
    let engine = harness.engine(&path).await?;
    let mut signals = engine.receive_signal("CommitText").await?;

    // The query answers inside the budget but only after the focus moved:
    // the answer still names A, so only the post-query epoch re-check can
    // prevent the commit.
    *harness.context_reply.lock().unwrap() = ContextReply::DelayedPath(context.to_string(), 120);
    let epoch = harness.focus_epoch();
    harness.effects.send(EngineEffect::targeted(
        Some(path.to_string()),
        epoch,
        Effect::CommitText("blocked".into()),
    ))?;
    tokio::time::sleep(Duration::from_millis(30)).await;
    harness.focus_out(&path, context).await?;

    let dropped = tokio::time::timeout(Duration::from_millis(400), signals.next()).await;
    assert!(
        dropped.is_err(),
        "a focus change during the context query must invalidate the commit"
    );

    Ok(())
}

#[tokio::test]
async fn context_capacity_fails_closed_across_engine_objects() -> anyhow::Result<()> {
    let mut harness = Harness::new().await?;
    let path = harness.create_engine().await?;
    harness.call(&path, "Enable", &()).await?;

    for index in 0..=MAX_CONTEXTS {
        let context = format!("/org/freedesktop/IBus/InputContext_many_{index}");
        harness.focus_in(&path, &context, EDITOR_CLIENT).await?;
        harness.focus_out(&path, &context).await?;
    }
    assert!(harness.core.lock().unwrap().context_capacity_exceeded());

    // The overflow context must fail closed for both the checkbox and the
    // Start row rather than starting an unverified session.
    harness
        .focus_in(
            &path,
            "/org/freedesktop/IBus/InputContext_many_overflow",
            EDITOR_CLIENT,
        )
        .await?;
    harness.set_content_type(&path, 0, 0).await?;
    harness.click(&path, CONTINUOUS_ROW).await?;
    harness.click(&path, START_ROW).await?;
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert!(
        harness.commands.try_recv().is_err(),
        "context overflow must not start dictation"
    );
    assert!(!harness.is_active());
    assert!(!harness.core.lock().unwrap().continuous_checked());

    let _ = &harness.server;
    Ok(())
}
