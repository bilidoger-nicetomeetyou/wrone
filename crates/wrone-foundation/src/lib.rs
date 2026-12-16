#![forbid(unsafe_code)]

//! Shared contracts, configuration, paths, IPC protocol and model metadata.
//!
//! This crate is the only dependency allowed by every other Wrone module.
//! It must stay free of platform-specific runtime dependencies so that the
//! headless test suite builds without GTK, dbus or ALSA development headers.

pub mod apps;
pub mod bundle;
pub mod config;
pub mod contracts;
pub mod error;
pub mod i18n;
pub mod ipc;
pub mod logging;
pub mod models;
pub mod paths;

pub use error::{Result, WroneError};

pub const APP_ID: &str = "dev.wrone";
pub const APP_NAME: &str = "wrone";
pub const PROTOCOL_VERSION: u16 = 1;
