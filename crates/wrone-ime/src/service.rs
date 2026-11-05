//! zbus implementation of the IBus engine object and factory.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, bail};
use serde::Serialize;
use tokio::sync::mpsc::UnboundedSender;
use wrone_foundation::ipc::Request;
use wrone_ime::{Effect, EngineCore, ImeAction, map_key};
use zbus::zvariant::{DynamicType, ObjectPath, OwnedObjectPath, StructureBuilder, Value};

pub const FACTORY_PATH: &str = "/org/freedesktop/IBus/Factory";
pub const ENGINE_PATH: &str = "/org/freedesktop/IBus/Engine/wrone";
pub const ENGINE_INTERFACE: &str = "org.freedesktop.IBus.Engine";

/// IBus asks the component's well-known name for a factory and calls
/// `CreateEngine` once per input context.
pub struct IbusFactory {
    engine_path: OwnedObjectPath,
}

#[zbus::interface(name = "org.freedesktop.IBus.Factory")]
impl IbusFactory {
    #[zbus(name = "CreateEngine")]
    fn create_engine(&self, name: String) -> zbus::fdo::Result<OwnedObjectPath> {
        if name != wrone_ime::ENGINE_NAME {
            return Err(zbus::fdo::Error::InvalidArgs(format!(
                "unsupported engine '{name}'"
            )));
        }
        Ok(self.engine_path.clone())
    }
}

pub struct IbusEngine {
    core: Arc<Mutex<EngineCore>>,
    commands: UnboundedSender<Request>,
    effects: UnboundedSender<Effect>,
}

impl IbusEngine {
    pub fn new(
        core: Arc<Mutex<EngineCore>>,
        commands: UnboundedSender<Request>,
        effects: UnboundedSender<Effect>,
    ) -> Self {
        Self {
            core,
            commands,
            effects,
        }
    }

    fn dispatch_with(&self, action: ImeAction) -> bool {
        let outcome = match self.core.lock() {
            Ok(mut core) => core.apply_action(action),
            Err(poisoned) => poisoned.into_inner().apply_action(action),
        };
        for effect in outcome.effects {
            let _ = self.effects.send(effect);
        }
        if let Some(request) = outcome.request
            && self.commands.send(request).is_err()
        {
            let _ = self
                .effects
                .send(Effect::Notify("wrone: IPC worker is not running".into()));
        }
        outcome.handled
    }

    fn clear_preedit(&self) {
        let effects = match self.core.lock() {
            Ok(mut core) => core.reset_preedit(),
            Err(poisoned) => poisoned.into_inner().reset_preedit(),
        };
        for effect in effects {
            let _ = self.effects.send(effect);
        }
    }
}

#[zbus::interface(name = "org.freedesktop.IBus.Engine")]
impl IbusEngine {
    #[zbus(name = "ProcessKeyEvent")]
    fn process_key_event(&self, keyval: u32, _keycode: u32, state: u32) -> bool {
        match map_key(keyval, state) {
            Some(action) => self.dispatch_with(action),
            None => false,
        }
    }

    #[zbus(name = "FocusIn")]
    fn focus_in(&self) {}

    #[zbus(name = "FocusOut")]
    fn focus_out(&self) {
        self.clear_preedit();
    }

    #[zbus(name = "Reset")]
    fn reset(&self) {
        self.clear_preedit();
    }

    #[zbus(name = "Enable")]
    fn enable(&self) {}

    #[zbus(name = "Disable")]
    fn disable(&self) {
        self.clear_preedit();
    }

    #[zbus(name = "SetCursorLocation")]
    fn set_cursor_location(&self, _x: i32, _y: i32, _width: i32, _height: i32) {}

    #[zbus(name = "SetCapabilities")]
    fn set_capabilities(&self, _capabilities: u32) {}

    #[zbus(name = "SetSurroundingText")]
    fn set_surrounding_text(&self, text: Value<'_>, cursor: u32, anchor: u32) {
        let text: String = text.try_into().unwrap_or_default();
        match self.core.lock() {
            Ok(mut core) => core.set_surrounding_text(text, cursor, anchor),
            Err(poisoned) => poisoned
                .into_inner()
                .set_surrounding_text(text, cursor, anchor),
        }
    }

    #[zbus(name = "PropertyActivate")]
    fn property_activate(&self, _name: &str, _state: u32) {}

    #[zbus(name = "PropertyHide")]
    fn property_hide(&self, _name: &str) {}

    #[zbus(name = "PropertyShow")]
    fn property_show(&self, _name: &str) {}
}

/// Export the factory and engine objects on the IBus private bus.
pub async fn register(
    connection: &zbus::Connection,
    core: Arc<Mutex<EngineCore>>,
    commands: UnboundedSender<Request>,
    effects: UnboundedSender<Effect>,
) -> Result<()> {
    let engine_path = OwnedObjectPath::try_from(ENGINE_PATH).context("invalid engine path")?;
    let factory = IbusFactory {
        engine_path: engine_path.clone(),
    };
    if !connection
        .object_server()
        .at(FACTORY_PATH, factory)
        .await
        .context("cannot export the IBus factory")?
    {
        bail!("IBus factory path is already registered: {FACTORY_PATH}");
    }
    let engine = IbusEngine::new(core, commands, effects);
    if !connection
        .object_server()
        .at(engine_path, engine)
        .await
        .context("cannot export the IBus engine")?
    {
        bail!("IBus engine path is already registered: {ENGINE_PATH}");
    }
    Ok(())
}

/// Forward engine effects to the panel as IBus signals. Runs on its own task;
/// the D-Bus interface only enqueues effects.
pub async fn emit_effects(
    mut effects: tokio::sync::mpsc::UnboundedReceiver<Effect>,
    connection: zbus::Connection,
) {
    let path = match ObjectPath::try_from(ENGINE_PATH) {
        Ok(path) => path,
        Err(err) => {
            tracing::error!(error = %err, "invalid engine object path");
            return;
        }
    };

    while let Some(effect) = effects.recv().await {
        match effect {
            Effect::UpdatePreedit { text, cursor } => {
                let body = (ibus_text(&text), cursor, true, 0u32);
                emit(&connection, &path, "UpdatePreeditText", &body).await;
            }
            Effect::HidePreedit => {
                emit(&connection, &path, "HidePreeditText", &()).await;
            }
            Effect::CommitText(text) => {
                let body = (ibus_text(&text),);
                emit(&connection, &path, "CommitText", &body).await;
            }
            Effect::Notify(message) => notify(&message),
        }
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
    use wrone_foundation::ipc::{DictationMode, SpeakSource};
    use wrone_ime::{
        IBUS_CONTROL_MASK, IBUS_MOD1_MASK, KEYVAL_ESCAPE, KEYVAL_R_LOWER, KEYVAL_SPACE,
    };

    fn engine() -> (
        IbusEngine,
        Arc<Mutex<EngineCore>>,
        tokio::sync::mpsc::UnboundedReceiver<Request>,
    ) {
        let core = Arc::new(Mutex::new(EngineCore::new()));
        let (commands, requests) = tokio::sync::mpsc::unbounded_channel();
        let (effects, _effect_rx) = tokio::sync::mpsc::unbounded_channel();
        (
            IbusEngine::new(core.clone(), commands, effects),
            core,
            requests,
        )
    }

    #[test]
    fn factory_accepts_only_wrone() {
        let factory = IbusFactory {
            engine_path: OwnedObjectPath::try_from(ENGINE_PATH).unwrap(),
        };
        assert!(factory.create_engine("wrone".into()).is_ok());
        assert!(factory.create_engine("xkb:us::eng".into()).is_err());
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
    fn process_key_event_starts_dictation_without_blocking() {
        let (engine, _core, mut requests) = engine();
        let ctrl_alt = IBUS_CONTROL_MASK | IBUS_MOD1_MASK;
        assert!(engine.process_key_event(KEYVAL_SPACE, 65, ctrl_alt));
        assert_eq!(
            requests.try_recv().unwrap(),
            Request::StartDictation {
                mode: DictationMode::Toggle
            }
        );
    }

    #[test]
    fn escape_is_forwarded_when_idle() {
        let (engine, _core, mut requests) = engine();
        assert!(!engine.process_key_event(KEYVAL_ESCAPE, 9, 0));
        assert!(requests.try_recv().is_err());
    }

    #[test]
    fn speak_uses_surrounding_text_selection() {
        let (engine, core, mut requests) = engine();
        engine.set_surrounding_text(Value::from("朗读这一段"), 2, 5);
        assert!(engine.process_key_event(KEYVAL_R_LOWER, 27, IBUS_CONTROL_MASK | IBUS_MOD1_MASK));
        assert_eq!(
            requests.try_recv().unwrap(),
            Request::Speak {
                text: Some("这一段".into()),
                source: SpeakSource::Selection,
            }
        );
        assert_eq!(
            core.lock().unwrap().selected_text().as_deref(),
            Some("这一段")
        );
    }
}
