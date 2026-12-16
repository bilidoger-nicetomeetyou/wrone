//! StatusNotifierItem object and watcher registration (W-017).
//!
//! The item is deliberately independent of a specific desktop shell. GNOME
//! needs the Ubuntu AppIndicator extension, which implements
//! `org.kde.StatusNotifierWatcher`; when that service is absent registration
//! degrades to a log message instead of crashing.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use anyhow::Context;
use serde::Serialize;
use tokio::sync::mpsc::UnboundedSender;
use wrone_foundation::i18n::gettext;
use zbus::Connection;
use zbus::zvariant::{ObjectPath, OwnedObjectPath, StructureBuilder, Type, Value};

use super::menu::{MENU_PATH, MenuAction};
use super::status::TrayStatus;

pub const SNI_PATH: &str = "/StatusNotifierItem";
pub const SNI_INTERFACE: &str = "org.kde.StatusNotifierItem";
pub const WATCHER_SERVICE: &str = "org.kde.StatusNotifierWatcher";
pub const WATCHER_PATH: &str = "/StatusNotifierWatcher";
pub const WATCHER_INTERFACE: &str = "org.kde.StatusNotifierWatcher";

#[derive(Debug, Clone, Serialize, Type)]
pub struct ToolTip {
    pub icon_name: String,
    pub icon_pixmap: Vec<(i32, i32, Vec<u8>)>,
    pub title: String,
    pub subtitle: String,
}

impl From<TrayStatus> for ToolTip {
    fn from(status: TrayStatus) -> Self {
        Self {
            icon_name: status.icon_name().to_string(),
            icon_pixmap: Vec::new(),
            title: "Wrone".to_string(),
            subtitle: status.localized_label(),
        }
    }
}

impl From<ToolTip> for Value<'_> {
    fn from(tip: ToolTip) -> Self {
        let structure = StructureBuilder::new()
            .add_field(tip.icon_name)
            .add_field(tip.icon_pixmap)
            .add_field(tip.title)
            .add_field(tip.subtitle)
            .build()
            .expect("tooltip structure is never empty");
        Value::Structure(structure)
    }
}

/// Shared, cheap-to-clone status cell used by the D-Bus property getters and
/// the event loop.
#[derive(Debug, Clone)]
pub struct TrayState {
    status: Arc<RwLock<TrayStatus>>,
}

impl Default for TrayState {
    fn default() -> Self {
        Self::new(TrayStatus::Idle)
    }
}

impl TrayState {
    pub fn new(status: TrayStatus) -> Self {
        Self {
            status: Arc::new(RwLock::new(status)),
        }
    }

    pub fn get(&self) -> TrayStatus {
        *self
            .status
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Store a new status. Returns `false` when the value did not change so
    /// callers can skip redundant D-Bus signals.
    pub fn set(&self, status: TrayStatus) -> bool {
        let mut current = self
            .status
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if *current == status {
            return false;
        }
        *current = status;
        true
    }
}

/// The exported `org.kde.StatusNotifierItem` object.
pub struct StatusNotifierItem {
    state: TrayState,
    menu_path: OwnedObjectPath,
    actions: UnboundedSender<MenuAction>,
}

impl StatusNotifierItem {
    pub fn new(actions: UnboundedSender<MenuAction>) -> (Self, TrayState) {
        let state = TrayState::default();
        let menu_path = OwnedObjectPath::try_from(MENU_PATH).expect("valid menu object path");
        (
            Self {
                state: state.clone(),
                menu_path,
                actions,
            },
            state,
        )
    }

    fn tooltip(&self) -> ToolTip {
        ToolTip::from(self.state.get())
    }
}

#[zbus::interface(name = "org.kde.StatusNotifierItem")]
impl StatusNotifierItem {
    #[zbus(property)]
    fn category(&self) -> &str {
        "ApplicationStatus"
    }

    #[zbus(property)]
    fn id(&self) -> &str {
        "wrone"
    }

    #[zbus(property)]
    fn title(&self) -> &str {
        "Wrone"
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        self.state.get().sni_status()
    }

    #[zbus(property)]
    fn window_id(&self) -> i32 {
        0
    }

    #[zbus(property)]
    fn icon_name(&self) -> &str {
        self.state.get().icon_name()
    }

    #[zbus(property)]
    fn icon_pixmap(&self) -> Vec<(i32, i32, Vec<u8>)> {
        Vec::new()
    }

    #[zbus(property)]
    fn overlay_icon_name(&self) -> &str {
        ""
    }

    #[zbus(property)]
    fn overlay_icon_pixmap(&self) -> Vec<(i32, i32, Vec<u8>)> {
        Vec::new()
    }

    #[zbus(property)]
    fn attention_icon_name(&self) -> &str {
        "dialog-error-symbolic"
    }

    #[zbus(property)]
    fn attention_icon_pixmap(&self) -> Vec<(i32, i32, Vec<u8>)> {
        Vec::new()
    }

    #[zbus(property)]
    fn attention_movie_name(&self) -> &str {
        ""
    }

    #[zbus(property)]
    fn tool_tip(&self) -> ToolTip {
        self.tooltip()
    }

    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn menu(&self) -> OwnedObjectPath {
        self.menu_path.clone()
    }

    #[zbus(name = "Activate")]
    fn activate(&self, _x: i32, _y: i32) {
        // Focus-triggered dictation is the only dictation entry point. A plain
        // icon click is intentionally inert; the menu carries every action.
    }

    #[zbus(name = "SecondaryActivate")]
    fn secondary_activate(&self, _x: i32, _y: i32) {
        let _ = self.actions.send(MenuAction::SpeakLastTranscript);
    }

    #[zbus(name = "ContextMenu")]
    fn context_menu(&self, _x: i32, _y: i32) {}

    #[zbus(name = "Scroll")]
    fn scroll(&self, _delta: i32, _orientation: &str) {}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Registration {
    Registered,
    WatcherUnavailable,
}

/// Ask the StatusNotifierWatcher to display the item. A missing watcher is an
/// expected environment (for example a GNOME session without the Ubuntu
/// AppIndicator extension), not an error.
pub async fn register_with_watcher(
    connection: &Connection,
    service: &str,
) -> anyhow::Result<Registration> {
    let proxy = zbus::Proxy::new(connection, WATCHER_SERVICE, WATCHER_PATH, WATCHER_INTERFACE)
        .await
        .with_context(|| gettext("cannot create the StatusNotifierWatcher proxy"))?;

    match proxy
        .call_method("RegisterStatusNotifierItem", &(service))
        .await
    {
        Ok(_) => Ok(Registration::Registered),
        Err(zbus::Error::MethodError(name, _, _))
            if matches!(
                name.as_str(),
                "org.freedesktop.DBus.Error.ServiceUnknown"
                    | "org.freedesktop.DBus.Error.NameHasNoOwner"
            ) =>
        {
            Ok(Registration::WatcherUnavailable)
        }
        Err(err) => Err(err).with_context(|| gettext("RegisterStatusNotifierItem failed")),
    }
}

/// Read the watcher's item list. Used by diagnostics and evidence scripts;
/// returns an error when no watcher is present.
pub async fn registered_items(connection: &Connection) -> anyhow::Result<Vec<String>> {
    let proxy =
        zbus::Proxy::new(connection, WATCHER_SERVICE, WATCHER_PATH, WATCHER_INTERFACE).await?;
    proxy
        .get_property::<Vec<String>>("RegisteredStatusNotifierItems")
        .await
        .with_context(|| gettext("cannot read RegisteredStatusNotifierItems"))
}

/// Emit the signals a StatusNotifierHost needs after a status change. Some
/// hosts only listen for `NewIcon`/`NewToolTip`, while others follow the
/// standard PropertiesChanged signal, so both are emitted.
pub async fn publish_status(
    connection: &Connection,
    state: &TrayState,
    status: TrayStatus,
) -> zbus::Result<()> {
    if !state.set(status) {
        return Ok(());
    }
    let path = ObjectPath::try_from(SNI_PATH).expect("valid SNI object path");
    connection
        .emit_signal(
            None::<&str>,
            path.clone(),
            SNI_INTERFACE,
            "NewStatus",
            &(status.sni_status(),),
        )
        .await?;
    connection
        .emit_signal(None::<&str>, path.clone(), SNI_INTERFACE, "NewIcon", &())
        .await?;
    connection
        .emit_signal(None::<&str>, path.clone(), SNI_INTERFACE, "NewToolTip", &())
        .await?;

    let mut changed: HashMap<String, Value<'static>> = HashMap::new();
    changed.insert("Status".to_string(), Value::from(status.sni_status()));
    changed.insert("IconName".to_string(), Value::from(status.icon_name()));
    changed.insert("ToolTip".to_string(), Value::from(ToolTip::from(status)));
    connection
        .emit_signal(
            None::<&str>,
            path,
            "org.freedesktop.DBus.Properties",
            "PropertiesChanged",
            &(SNI_INTERFACE, changed, Vec::<String>::new()),
        )
        .await
}

pub fn bus_name(pid: u32, suffix: u32) -> String {
    format!("org.kde.StatusNotifierItem-{pid}-{suffix}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tooltip_follows_the_status() {
        let tip = ToolTip::from(TrayStatus::Listening);
        assert_eq!(tip.title, "Wrone");
        assert_eq!(tip.subtitle, "Listening");
        assert_eq!(tip.icon_name, TrayStatus::Listening.icon_name());
        assert!(tip.icon_pixmap.is_empty());
    }

    #[test]
    fn bus_name_matches_the_status_notifier_convention() {
        assert_eq!(
            bus_name(1234, 1),
            "org.kde.StatusNotifierItem-1234-1".to_string()
        );
    }

    #[test]
    fn state_is_shared_and_updated() {
        let (item, state) = StatusNotifierItem::new(tokio::sync::mpsc::unbounded_channel().0);
        assert_eq!(state.get(), TrayStatus::Idle);
        assert_eq!(item.status(), "Active");
        state.set(TrayStatus::Error);
        assert_eq!(item.status(), "NeedsAttention");
        assert_eq!(item.tool_tip().subtitle, "Error");
        assert_eq!(item.icon_name(), "dialog-error-symbolic");
    }
}
