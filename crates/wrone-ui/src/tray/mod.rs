//! Tray indicator (StatusNotifierItem + DBusMenu) for W-017.
//!
//! Everything here is pure Rust `zbus`; the default workspace build does not
//! link GTK or libadwaita.

pub mod ipc;
pub mod menu;
pub mod service;
pub mod sni;
pub mod status;

pub use ipc::{TrayEvent, TrayIpc};
pub use menu::{MENU_INTERFACE, MENU_PATH, MenuAction};
pub use service::run;
pub use sni::{
    Registration, SNI_INTERFACE, SNI_PATH, StatusNotifierItem, TrayState, WATCHER_INTERFACE,
    WATCHER_PATH, WATCHER_SERVICE,
};
pub use status::TrayStatus;
