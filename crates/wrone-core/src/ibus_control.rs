//! Read-only IBus daemon queries for `wrone doctor`.
//!
//! Engine selection and recording are owned by the IBus focus path
//! (`FocusInId` / `FocusOutId`, ADR-013). This module must never mutate the
//! global engine.

use std::path::PathBuf;

use wrone_foundation::{Result, WroneError};

#[zbus::proxy(
    interface = "org.freedesktop.IBus",
    default_service = "org.freedesktop.IBus",
    default_path = "/org/freedesktop/IBus"
)]
trait IbusDaemon {
    /// IBus returns an `IBusEngineDesc` wrapped in a D-Bus variant.
    fn get_global_engine(&self) -> zbus::Result<zbus::zvariant::OwnedValue>;
}

/// Locate the address of the IBus private message bus.
///
/// IBus 1.5.34 does not expose `GetGlobalEngine` on the session bus; it runs
/// its own bus and publishes the address in
/// `$XDG_CONFIG_HOME/ibus/bus/<machine-id>-<display>`. `IBUS_ADDRESS` wins when
/// set, matching libibus.
pub fn discover_ibus_address() -> Result<String> {
    if let Some(address) = std::env::var_os("IBUS_ADDRESS") {
        let address = address.to_string_lossy().trim().to_string();
        if !address.is_empty() {
            return Ok(address);
        }
    }

    let directory = ibus_bus_directory()?;
    let display = current_display_key();
    let mut files = std::fs::read_dir(&directory)
        .map_err(|err| {
            WroneError::Ipc(format!(
                "cannot read IBus bus directory {}: {err}",
                directory.display()
            ))
        })?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.is_file())
        .collect::<Vec<_>>();
    files.sort_by_key(|path| {
        std::fs::metadata(path)
            .and_then(|meta| meta.modified())
            .ok()
    });
    files.reverse();

    let preferred = display.as_ref().and_then(|display| {
        let suffix = format!("-{display}");
        files.iter().find(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.ends_with(&suffix))
        })
    });
    let path = preferred.or_else(|| files.first()).ok_or_else(|| {
        WroneError::Ipc(format!(
            "no IBus bus address file in {}; is ibus-daemon running?",
            directory.display()
        ))
    })?;

    let text = std::fs::read_to_string(path).map_err(|err| {
        WroneError::Ipc(format!(
            "cannot read IBus bus address file {}: {err}",
            path.display()
        ))
    })?;
    parse_ibus_address_file(&text).ok_or_else(|| {
        WroneError::Ipc(format!(
            "IBus bus address file {} has no IBUS_ADDRESS entry",
            path.display()
        ))
    })
}

fn ibus_bus_directory() -> Result<PathBuf> {
    if let Some(config) = std::env::var_os("XDG_CONFIG_HOME") {
        return Ok(PathBuf::from(config).join("ibus/bus"));
    }
    let home =
        std::env::var_os("HOME").ok_or_else(|| WroneError::Config("HOME is not set".into()))?;
    Ok(PathBuf::from(home).join(".config/ibus/bus"))
}

fn current_display_key() -> Option<String> {
    let display = std::env::var("WAYLAND_DISPLAY")
        .ok()
        .filter(|value| !value.is_empty())
        .or_else(|| {
            std::env::var("DISPLAY")
                .ok()
                .filter(|value| !value.is_empty())
        })?;
    let key = display.trim_start_matches(':').replace('/', "_");
    if key.is_empty() { None } else { Some(key) }
}

/// `IBusEngineDesc` is `(type_name, attachments, name, ...)`. Only the third
/// field (the unique engine name) is needed for the doctor report.
fn engine_name_from_descriptor(descriptor: zbus::zvariant::OwnedValue) -> Result<String> {
    let structure = zbus::zvariant::Structure::try_from(descriptor).map_err(|err| {
        WroneError::Ipc(format!(
            "GetGlobalEngine returned an unexpected variant: {err}"
        ))
    })?;
    let name = structure
        .fields()
        .get(2)
        .ok_or_else(|| WroneError::Ipc("GetGlobalEngine descriptor has no name".into()))?
        .downcast_ref::<String>()
        .map_err(|err| WroneError::Ipc(format!("GetGlobalEngine name is not a string: {err}")))?;
    Ok(name.clone())
}

pub fn parse_ibus_address_file(contents: &str) -> Option<String> {
    contents.lines().find_map(|line| {
        line.trim()
            .strip_prefix("IBUS_ADDRESS=")
            .map(str::trim)
            .filter(|address| !address.is_empty())
            .map(ToString::to_string)
    })
}

/// Real IBus implementation over the private bus.
pub struct ZbusIbusControl {
    connection: zbus::Connection,
}

impl ZbusIbusControl {
    pub async fn connect() -> Result<Self> {
        let address = discover_ibus_address()?;
        let connection = zbus::connection::Builder::address(address.as_str())
            .map_err(|err| WroneError::Ipc(format!("invalid IBus bus address '{address}': {err}")))?
            .build()
            .await
            .map_err(|err| {
                WroneError::Ipc(format!(
                    "cannot connect to the IBus bus at {address}: {err}"
                ))
            })?;
        Ok(Self { connection })
    }

    async fn proxy(&self) -> Result<IbusDaemonProxy<'_>> {
        IbusDaemonProxy::new(&self.connection)
            .await
            .map_err(|err| WroneError::Ipc(format!("cannot reach org.freedesktop.IBus: {err}")))
    }

    /// Read the currently selected engine. This is diagnostic only; Wrone
    /// never switches the engine itself (ADR-013).
    pub async fn get_global_engine(&self) -> Result<String> {
        let descriptor = self
            .proxy()
            .await?
            .get_global_engine()
            .await
            .map_err(|err| WroneError::Ipc(format!("GetGlobalEngine failed: {err}")))?;
        engine_name_from_descriptor(descriptor)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[tokio::test]
    async fn live_ibus_read_when_configured() {
        if std::env::var("WRONE_LIVE_IBUS").ok().as_deref() != Some("1") {
            return;
        }
        let control = ZbusIbusControl::connect().await.unwrap();
        let current = control.get_global_engine().await.unwrap();
        assert!(!current.is_empty());
    }

    #[test]
    fn ibus_address_file_is_parsed() {
        let text = "# generated by ibus-daemon\nIBUS_ADDRESS=unix:path=/tmp/ibus-test,guid=abc\nIBUS_DAEMON_PID=1\n";
        assert_eq!(
            parse_ibus_address_file(text).as_deref(),
            Some("unix:path=/tmp/ibus-test,guid=abc")
        );
        assert_eq!(parse_ibus_address_file("# nothing\n"), None);
    }
}
