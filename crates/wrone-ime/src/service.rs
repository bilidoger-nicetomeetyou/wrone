//! zbus implementation of the IBus engine object and factory.
//!
//! Context identity comes from `FocusInId`/`FocusOutId`, never from the engine
//! object path: Ubuntu runs IBus with `use-global-engine=true`, which shares a
//! single engine proxy across input contexts. The factory still returns a
//! unique path per `CreateEngine` call so the non-global mode also works; all
//! objects share one [`EngineCore`], command queue and IPC connection.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::Serialize;
use tokio::sync::mpsc::UnboundedSender;
use wrone_foundation::ipc::Request;
use zbus::names::BusName;
use zbus::zvariant::{DynamicType, ObjectPath, OwnedObjectPath, StructureBuilder, Value};

use crate::{Effect, EngineCore, EngineEffect, EngineOutcome, MAX_ENGINE_OBJECTS};

pub const FACTORY_PATH: &str = "/org/freedesktop/IBus/Factory";
pub const ENGINE_PATH_PREFIX: &str = "/org/freedesktop/IBus/Engine/wrone";
pub const ENGINE_INTERFACE: &str = "org.freedesktop.IBus.Engine";
/// IBus daemon name/path on the private IBus bus.
pub const IBUS_BUS_NAME: &str = "org.freedesktop.IBus";
pub const IBUS_PATH: &str = "/org/freedesktop/IBus";
/// Fail closed when the daemon cannot confirm the focused input context in
/// time. This bounds, but cannot eliminate, the global-engine commit race.
const CONTEXT_QUERY_TIMEOUT: Duration = Duration::from_millis(250);

/// Shared state for one engine object.
#[derive(Clone)]
struct EngineHandle {
    path: String,
    core: Arc<Mutex<EngineCore>>,
    commands: UnboundedSender<Request>,
    effects: UnboundedSender<EngineEffect>,
}

impl EngineHandle {
    fn with_core<T>(&self, f: impl FnOnce(&mut EngineCore) -> T) -> T {
        match self.core.lock() {
            Ok(mut core) => f(&mut core),
            Err(poisoned) => f(&mut poisoned.into_inner()),
        }
    }

    fn dispatch(&self, outcome: EngineOutcome) {
        self.dispatch_parts(outcome.effects, outcome.request);
    }

    fn dispatch_parts(&self, effects: Vec<EngineEffect>, request: Option<Request>) {
        for effect in effects {
            let _ = self.effects.send(effect);
        }
        if let Some(request) = request
            && self.commands.send(request).is_err()
        {
            let _ = self.effects.send(EngineEffect::notification(
                "wrone: IPC worker is not running",
            ));
        }
    }

    /// GNOME Shell closes the candidate popup on the click that gives a text
    /// field focus, and may also close it on the click that lands on a row.
    /// Re-send the table shortly after the pointer event so the bar stays
    /// visible for mouse users, without a periodic refresh.
    fn refresh_bar_after_click(&self) {
        let handle = self.clone();
        let epoch = self.with_core(|core| core.focus_epoch());
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            let outcome = handle.with_core(|core| {
                if core.focus_epoch() != epoch {
                    return EngineOutcome::default();
                }
                core.refresh_ui()
            });
            handle.dispatch(outcome);
        });
    }
}

/// IBus asks the component's well-known name for a factory and calls
/// `CreateEngine` once per engine object.
pub struct IbusFactory {
    connection: zbus::Connection,
    core: Arc<Mutex<EngineCore>>,
    commands: UnboundedSender<Request>,
    effects: UnboundedSender<EngineEffect>,
    next_engine: AtomicU64,
}

#[zbus::interface(name = "org.freedesktop.IBus.Factory", spawn = false)]
impl IbusFactory {
    #[zbus(name = "CreateEngine")]
    async fn create_engine(&self, name: String) -> zbus::fdo::Result<OwnedObjectPath> {
        if name != crate::ENGINE_NAME {
            return Err(zbus::fdo::Error::InvalidArgs(format!(
                "unsupported engine '{name}'"
            )));
        }
        let id = self.next_engine.fetch_add(1, Ordering::AcqRel) + 1;
        if id > MAX_ENGINE_OBJECTS {
            tracing::error!(
                limit = MAX_ENGINE_OBJECTS,
                "wrone: engine object limit reached; refusing CreateEngine"
            );
            return Err(zbus::fdo::Error::LimitsExceeded(format!(
                "wrone engine object limit ({MAX_ENGINE_OBJECTS}) reached"
            )));
        }
        let path = format!("{ENGINE_PATH_PREFIX}/{id}");
        let engine_path = OwnedObjectPath::try_from(path.clone()).map_err(|err| {
            zbus::fdo::Error::Failed(format!("invalid engine object path '{path}': {err}"))
        })?;
        let engine = IbusEngine {
            handle: EngineHandle {
                path: path.clone(),
                core: Arc::clone(&self.core),
                commands: self.commands.clone(),
                effects: self.effects.clone(),
            },
        };
        let registered = self
            .connection
            .object_server()
            .at(engine_path.clone(), engine)
            .await
            .map_err(|err| {
                zbus::fdo::Error::Failed(format!("cannot export engine '{path}': {err}"))
            })?;
        if !registered {
            return Err(zbus::fdo::Error::Failed(format!(
                "engine path is already registered: {path}"
            )));
        }
        tracing::debug!(path, "IBus engine object created");
        Ok(engine_path)
    }
}

pub struct IbusEngine {
    handle: EngineHandle,
}

#[zbus::interface(name = "org.freedesktop.IBus.Engine", spawn = false)]
impl IbusEngine {
    #[zbus(name = "ProcessKeyEvent")]
    fn process_key_event(&self, keyval: u32, _keycode: u32, state: u32) -> bool {
        match self.handle.with_core(|core| core.key_event(keyval, state)) {
            Some(outcome) => {
                let handled = outcome.handled;
                self.handle.dispatch_parts(outcome.effects, outcome.request);
                handled
            }
            None => false,
        }
    }

    /// Candidate clicks are forwarded by `ibus-daemon`, which owns
    /// `org.freedesktop.IBus`; reject direct calls from any other peer. The
    /// engine core additionally checks that the bar is visible and that the
    /// focus/session still match.
    #[zbus(name = "CandidateClicked")]
    async fn candidate_clicked(
        &self,
        #[zbus(header)] header: zbus::message::Header<'_>,
        #[zbus(connection)] connection: &zbus::Connection,
        index: u32,
        button: u32,
        state: u32,
    ) {
        if !sender_is_ibus_daemon(connection, header.sender()).await {
            tracing::warn!(
                sender = header
                    .sender()
                    .map(|name| name.as_str())
                    .unwrap_or("<none>"),
                local = connection
                    .unique_name()
                    .map(|name| name.as_str())
                    .unwrap_or("<none>"),
                "rejecting CandidateClicked from a non-IBus peer"
            );
            return;
        }
        let outcome = self
            .handle
            .with_core(|core| core.candidate_clicked(index, button, state));
        self.handle.dispatch_parts(outcome.effects, outcome.request);
        self.handle.refresh_bar_after_click();
    }

    #[zbus(name = "FocusIn")]
    fn focus_in(&self) {
        let outcome = self
            .handle
            .with_core(|core| core.focus_in(&self.handle.path));
        self.handle.dispatch(outcome);
        self.handle.refresh_bar_after_click();
    }

    #[zbus(name = "FocusInId")]
    fn focus_in_id(&self, object_path: String, client: String) {
        let outcome = self
            .handle
            .with_core(|core| core.focus_in_id(&self.handle.path, &object_path, &client));
        self.handle.dispatch(outcome);
        self.handle.refresh_bar_after_click();
    }

    #[zbus(name = "FocusOut")]
    fn focus_out(&self) {
        let outcome = self
            .handle
            .with_core(|core| core.focus_out(&self.handle.path));
        self.handle.dispatch(outcome);
    }

    #[zbus(name = "FocusOutId")]
    fn focus_out_id(&self, object_path: String) {
        let outcome = self
            .handle
            .with_core(|core| core.focus_out_id(&self.handle.path, &object_path));
        self.handle.dispatch(outcome);
    }

    #[zbus(name = "Reset")]
    fn reset(&self) {
        let outcome = self.handle.with_core(|core| core.reset(&self.handle.path));
        self.handle.dispatch(outcome);
        // Applications send `Reset` on a click inside the same field, and
        // GNOME Shell closes the candidate popup on that click. Re-send the
        // bar shortly afterwards so it does not disappear until focus moves.
        self.handle.refresh_bar_after_click();
    }

    #[zbus(name = "Enable")]
    fn enable(&self) {
        let outcome = self.handle.with_core(|core| core.enable(&self.handle.path));
        self.handle.dispatch(outcome);
    }

    #[zbus(name = "Disable")]
    fn disable(&self) {
        let outcome = self
            .handle
            .with_core(|core| core.disable(&self.handle.path));
        self.handle.dispatch(outcome);
    }

    #[zbus(name = "SetCursorLocation")]
    fn set_cursor_location(&self, _x: i32, _y: i32, _width: i32, _height: i32) {}

    #[zbus(name = "SetCapabilities")]
    fn set_capabilities(&self, _capabilities: u32) {}

    #[zbus(name = "SetSurroundingText")]
    fn set_surrounding_text(&self, text: Value<'_>, cursor: u32, anchor: u32) {
        let text: String = text.try_into().unwrap_or_default();
        self.handle
            .with_core(|core| core.set_surrounding_text(text, cursor, anchor));
    }

    #[zbus(name = "PropertyActivate")]
    fn property_activate(&self, _name: &str, _state: u32) {}

    #[zbus(name = "PropertyHide")]
    fn property_hide(&self, _name: &str) {}

    #[zbus(name = "PropertyShow")]
    fn property_show(&self, _name: &str) {}

    /// IBus reads this property once per engine proxy and switches to
    /// `FocusInId`/`FocusOutId` when it is true. The daemon expects the
    /// property value itself to be a bare boolean, despite the upstream XML
    /// declaring `(b)`.
    #[zbus(property)]
    fn focus_id(&self) -> bool {
        true
    }

    /// Returning false keeps the surrounding-text requirement off. The
    /// property must still be readable: IBus re-sends `FocusInId` after this
    /// delayed read completes, which upgrades a synthetic focus.
    #[zbus(property)]
    fn active_surrounding_text(&self) -> bool {
        false
    }

    /// Write-only `(uu)` property. `None` targets the context currently
    /// focused on this engine object.
    #[zbus(property)]
    fn set_content_type(&self, content_type: (u32, u32)) {
        let (purpose, hints) = content_type;
        let outcome = self
            .handle
            .with_core(|core| core.set_content_type(&self.handle.path, None, purpose, hints));
        self.handle.dispatch(outcome);
    }
}

/// Export the factory object on the IBus private bus. Engine objects are
/// created on demand by `Factory.CreateEngine`.
pub async fn register(
    connection: &zbus::Connection,
    core: Arc<Mutex<EngineCore>>,
    commands: UnboundedSender<Request>,
    effects: UnboundedSender<EngineEffect>,
) -> Result<()> {
    let factory = IbusFactory {
        connection: connection.clone(),
        core,
        commands,
        effects,
        next_engine: AtomicU64::new(0),
    };
    if !connection
        .object_server()
        .at(FACTORY_PATH, factory)
        .await
        .context("cannot export the IBus factory")?
    {
        bail!("IBus factory path is already registered: {FACTORY_PATH}");
    }
    Ok(())
}

/// Forward engine effects to the panel as IBus signals. Runs on its own task;
/// the D-Bus interface only enqueues effects.
///
/// Visible effects are dropped when their focus epoch or target engine object
/// no longer matches the engine core, so a `CommitText` queued before
/// `FocusOut` can never land in the next application.
pub async fn emit_effects(
    effects: tokio::sync::mpsc::UnboundedReceiver<EngineEffect>,
    connection: zbus::Connection,
    core: Arc<Mutex<EngineCore>>,
) {
    emit_effects_on(effects, connection, core, IBUS_BUS_NAME).await;
}

/// Same as [`emit_effects`], but queries `bus_name` for `CurrentInputContext`.
/// Tests point this at a private bus that implements the IBus daemon object.
pub async fn emit_effects_on(
    mut effects: tokio::sync::mpsc::UnboundedReceiver<EngineEffect>,
    connection: zbus::Connection,
    core: Arc<Mutex<EngineCore>>,
    bus_name: &str,
) {
    while let Some(effect) = effects.recv().await {
        let (current, expected_context) = {
            let core = match core.lock() {
                Ok(core) => core,
                Err(poisoned) => poisoned.into_inner(),
            };
            (
                core.effect_is_current(&effect),
                core.focused_context().map(str::to_owned),
            )
        };
        if !current {
            tracing::debug!(
                target = effect.target.as_deref().unwrap_or("<notification>"),
                epoch = effect.epoch,
                "dropping stale IBus engine effect"
            );
            continue;
        }

        // IBus global-engine mode shares one engine proxy across input
        // contexts. A commit that passed the epoch check can still race a
        // daemon-side focus switch, so confirm the daemon's current context
        // before sending text. A missing/mismatched answer drops the commit.
        // This narrows the race; it cannot make the check and the signal
        // atomic (ADR-013 bounded residual).
        if matches!(effect.effect, Effect::CommitText(_)) {
            let actual = current_input_context(&connection, bus_name).await;
            if expected_context.is_none() || actual.as_deref() != expected_context.as_deref() {
                tracing::warn!(
                    expected = expected_context.as_deref().unwrap_or("<none>"),
                    actual = actual.as_deref().unwrap_or("<unavailable>"),
                    "dropping commit without a confirmed input context"
                );
                continue;
            }
            // The query yielded; a focus event may have advanced the epoch in
            // the meantime. Re-check before the irreversible signal.
            let still_current = {
                let core = match core.lock() {
                    Ok(core) => core,
                    Err(poisoned) => poisoned.into_inner(),
                };
                core.effect_is_current(&effect)
            };
            if !still_current {
                continue;
            }
        }
        emit_one(&connection, &effect).await;
    }
}

/// Read `CurrentInputContext` through an uncached `org.freedesktop.DBus.Properties.Get`.
///
/// The deprecated method of the same name logs a warning per call, and the
/// property must not be cached: stock IBus does not emit `PropertiesChanged`
/// for it, so a cached value could name a stale context.
async fn current_input_context(connection: &zbus::Connection, bus_name: &str) -> Option<String> {
    let builder: zbus::proxy::Builder<'_, zbus::Proxy<'_>> = zbus::proxy::Builder::new(connection);
    let builder = match builder
        .destination(bus_name)
        .and_then(|builder| builder.path(IBUS_PATH))
        .and_then(|builder| builder.interface(IBUS_BUS_NAME))
    {
        Ok(builder) => builder.cache_properties(zbus::proxy::CacheProperties::No),
        Err(err) => {
            tracing::warn!(error = %err, "cannot address the IBus daemon input context");
            return None;
        }
    };
    let proxy = match builder.build().await {
        Ok(proxy) => proxy,
        Err(err) => {
            tracing::warn!(error = %err, "cannot query the IBus daemon input context");
            return None;
        }
    };
    let reply = match tokio::time::timeout(
        CONTEXT_QUERY_TIMEOUT,
        proxy.get_property::<OwnedObjectPath>("CurrentInputContext"),
    )
    .await
    {
        Ok(Ok(path)) => path,
        Ok(Err(err)) => {
            tracing::warn!(error = %err, "IBus daemon rejected CurrentInputContext");
            return None;
        }
        Err(_) => {
            tracing::warn!("IBus daemon CurrentInputContext timed out");
            return None;
        }
    };
    Some(reply.to_string())
}

/// Whether `sender` is allowed to drive the floating bar.
///
/// Ubuntu's ibus-daemon runs a private D-Bus bus for its engines and is also
/// the bus daemon itself. A forwarded `CandidateClicked` therefore carries the
/// reserved sender `org.freedesktop.DBus`, and the daemon may not own the
/// well-known `org.freedesktop.IBus` name on that private bus, so an owner-only
/// check rejects every real click. The reserved name cannot be claimed by an
/// ordinary client, and all other peers still have to match the current
/// `org.freedesktop.IBus` owner (the session-bus topology).
fn is_ibus_sender(sender: Option<&zbus::names::UniqueName<'_>>, owner: Option<&str>) -> bool {
    let Some(sender) = sender else {
        return false;
    };
    if sender.as_str() == "org.freedesktop.DBus" {
        return true;
    }
    owner.is_some_and(|owner| owner == sender.as_str())
}

async fn sender_is_ibus_daemon(
    connection: &zbus::Connection,
    sender: Option<&zbus::names::UniqueName<'_>>,
) -> bool {
    if is_ibus_sender(sender, None) {
        return true;
    }
    let Ok(bus_name) = BusName::try_from(IBUS_BUS_NAME) else {
        return false;
    };
    let Ok(dbus) = zbus::fdo::DBusProxy::new(connection).await else {
        tracing::warn!("cannot query the bus daemon for the IBus owner");
        return false;
    };
    match dbus.get_name_owner(bus_name).await {
        Ok(owner) => is_ibus_sender(sender, Some(owner.as_str())),
        Err(err) => {
            tracing::warn!(error = %err, "cannot resolve the IBus daemon owner");
            false
        }
    }
}

async fn emit_one(connection: &zbus::Connection, effect: &EngineEffect) {
    let path = match effect.target.as_deref() {
        Some(target) => match ObjectPath::try_from(target) {
            Ok(path) => Some(path),
            Err(err) => {
                tracing::warn!(target, error = %err, "invalid engine object path");
                return;
            }
        },
        None => None,
    };

    match &effect.effect {
        Effect::UpdatePreedit { text, cursor } => {
            let Some(path) = path else {
                tracing::warn!("preedit effect without a target engine");
                return;
            };
            let body = (ibus_text(text), *cursor, true, 0u32);
            emit(connection, &path, "UpdatePreeditText", &body).await;
        }
        Effect::HidePreedit => {
            let Some(path) = path else {
                tracing::warn!("preedit effect without a target engine");
                return;
            };
            emit(connection, &path, "HidePreeditText", &()).await;
        }
        Effect::CommitText(text) => {
            let Some(path) = path else {
                tracing::warn!("commit effect without a target engine");
                return;
            };
            let body = (ibus_text(text),);
            emit(connection, &path, "CommitText", &body).await;
        }
        Effect::UpdateLookupTable(table) => {
            let Some(path) = path else {
                tracing::warn!("lookup-table effect without a target engine");
                return;
            };
            let body = (ibus_lookup_table(table), true);
            emit(connection, &path, "UpdateLookupTable", &body).await;
        }
        Effect::HideLookupTable => {
            let Some(path) = path else {
                tracing::warn!("lookup-table effect without a target engine");
                return;
            };
            emit(connection, &path, "HideLookupTable", &()).await;
        }
        Effect::UpdateAuxiliaryText(text) => {
            let Some(path) = path else {
                tracing::warn!("auxiliary-text effect without a target engine");
                return;
            };
            let body = (ibus_text(text), true);
            emit(connection, &path, "UpdateAuxiliaryText", &body).await;
        }
        Effect::HideAuxiliaryText => {
            let Some(path) = path else {
                tracing::warn!("auxiliary-text effect without a target engine");
                return;
            };
            emit(connection, &path, "HideAuxiliaryText", &()).await;
        }
        Effect::Notify(message) => notify(message),
    }
}

/// Build the D-Bus `IBusText` payload used by IBus engine signals.
///
/// IBus does not send plain strings over the wire. `CommitText` and
/// `UpdatePreeditText` carry a variant containing an `IBusText` serialized as
/// `(s a{sv} s v)`; the trailing variant holds an `IBusAttrList` serialized as
/// `(s a{sv} av)`. Emitting a bare string makes `ibus-daemon` log
/// `ibus_serializable_deserialize_object: should not be reached` and drop the
/// signal, so the text never reaches the focused application.
fn ibus_text(text: &str) -> Value<'static> {
    let attachments = || Value::from(HashMap::<String, Value<'static>>::new());
    let attr_list = StructureBuilder::new()
        .add_field("IBusAttrList")
        .append_field(attachments())
        .append_field(Value::from(Vec::<Value<'static>>::new()))
        .build()
        .expect("IBusAttrList is a non-empty structure");
    let text = StructureBuilder::new()
        .add_field("IBusText")
        .append_field(attachments())
        .add_field(text.to_string())
        .append_field(Value::Value(Box::new(Value::Structure(attr_list))))
        .build()
        .expect("IBusText is a non-empty structure");
    Value::Value(Box::new(Value::Structure(text)))
}

/// Serialize the floating bar as a native `IBusLookupTable`.
///
/// The wire format is `(s a{sv} u u b b i av av)`: class name, attachments,
/// page size, cursor position, cursor visibility, round, orientation,
/// candidates and labels. Each candidate/label is a variant holding an
/// `IBusText`.
fn ibus_lookup_table(table: &crate::LookupTable) -> Value<'static> {
    let attachments = || Value::from(HashMap::<String, Value<'static>>::new());
    let candidates: Vec<Value<'static>> =
        table.rows.iter().map(|row| ibus_text(&row.text)).collect();
    let labels: Vec<Value<'static>> = table.rows.iter().map(|row| ibus_text(&row.label)).collect();
    let lookup = StructureBuilder::new()
        .add_field("IBusLookupTable")
        .append_field(attachments())
        .add_field(table.rows.len() as u32)
        .add_field(table.cursor_pos)
        .add_field(table.cursor_visible)
        .add_field(false)
        // Vertical orientation: GNOME Shell stacks the rows.
        .add_field(1i32)
        .append_field(Value::from(candidates))
        .append_field(Value::from(labels))
        .build()
        .expect("IBusLookupTable is a non-empty structure");
    Value::Value(Box::new(Value::Structure(lookup)))
}

async fn emit<B>(connection: &zbus::Connection, path: &ObjectPath<'_>, member: &str, body: &B)
where
    B: Serialize + DynamicType,
{
    if let Err(err) = connection
        .emit_signal(None::<&str>, path.clone(), ENGINE_INTERFACE, member, body)
        .await
    {
        tracing::warn!(error = %err, member, "cannot emit IBus signal");
    }
}

fn notify(message: &str) {
    tracing::info!(message, "wrone-ime notification");
    if std::env::var_os("WRONE_NO_NOTIFY").is_some() {
        return;
    }
    let _ = std::process::Command::new("notify-send")
        .args(["--app-name=wrone", "Wrone", message])
        .spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_ibus_daemon_or_the_private_bus_may_drive_the_bar() {
        let bus = zbus::names::UniqueName::try_from("org.freedesktop.DBus").unwrap();
        let owner = zbus::names::UniqueName::try_from(":1.4").unwrap();
        let other = zbus::names::UniqueName::try_from(":1.5").unwrap();

        assert!(is_ibus_sender(Some(&bus), None), "private bus daemon");
        assert!(is_ibus_sender(Some(&owner), Some(":1.4")), "IBus owner");
        assert!(
            !is_ibus_sender(Some(&owner), Some(":1.5")),
            "owner mismatch"
        );
        assert!(!is_ibus_sender(Some(&other), None), "unowned peer");
        assert!(!is_ibus_sender(None, Some(":1.4")), "missing sender");
    }

    #[test]
    fn ibus_text_uses_the_serialized_object_wire_format() {
        let value = ibus_text("你好");
        assert_eq!(value.value_signature().to_string(), "v");

        let Value::Value(inner) = value else {
            panic!("IBusText payload must be a variant");
        };
        let Value::Structure(text) = *inner else {
            panic!("IBusText variant must hold a structure");
        };
        assert_eq!(text.signature().to_string(), "(sa{sv}sv)");
        let fields = text.fields();
        assert_eq!(fields[0], Value::from("IBusText"));
        assert_eq!(fields[1].value_signature().to_string(), "a{sv}");
        assert_eq!(fields[2], Value::from("你好"));

        let Value::Value(inner) = &fields[3] else {
            panic!("IBusText attributes must be a variant");
        };
        let Value::Structure(attrs) = &**inner else {
            panic!("IBusAttrList variant must hold a structure");
        };
        assert_eq!(attrs.signature().to_string(), "(sa{sv}av)");
        assert_eq!(attrs.fields()[0], Value::from("IBusAttrList"));
        assert_eq!(attrs.fields()[2].value_signature().to_string(), "av");

        let commit = (ibus_text("你好"),);
        assert_eq!(commit.signature().to_string(), "(v)");
        let preedit = (ibus_text("你好"), 2u32, true, 0u32);
        assert_eq!(preedit.signature().to_string(), "(vubu)");
    }

    #[test]
    fn lookup_table_uses_the_serialized_object_wire_format() {
        let table = crate::LookupTable {
            rows: vec![
                crate::LookupRow {
                    label: "\u{200b}".into(),
                    text: "▶ 开始听写".into(),
                },
                crate::LookupRow {
                    label: "☐".into(),
                    text: "连续".into(),
                },
            ],
            cursor_pos: 0,
            cursor_visible: true,
        };
        let value = ibus_lookup_table(&table);
        let Value::Value(inner) = value else {
            panic!("IBusLookupTable payload must be a variant");
        };
        let Value::Structure(lookup) = *inner else {
            panic!("IBusLookupTable variant must hold a structure");
        };
        assert_eq!(lookup.signature().to_string(), "(sa{sv}uubbiavav)");
        let fields = lookup.fields();
        assert_eq!(fields[0], Value::from("IBusLookupTable"));
        assert_eq!(fields[2], Value::from(2u32), "page size");
        assert_eq!(fields[3], Value::from(0u32), "cursor position");
        assert_eq!(fields[4], Value::from(true), "cursor visible");
        assert_eq!(fields[5], Value::from(false), "round");
        assert_eq!(fields[6], Value::from(1i32), "vertical orientation");
        assert_eq!(fields[7].value_signature().to_string(), "av");
        assert_eq!(fields[8].value_signature().to_string(), "av");
        assert_eq!(
            (ibus_lookup_table(&table), true).signature().to_string(),
            "(vb)"
        );
    }
}
