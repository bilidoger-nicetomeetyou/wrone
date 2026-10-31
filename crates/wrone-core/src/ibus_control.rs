use std::path::PathBuf;
use std::time::Duration;

use async_trait::async_trait;
use tokio::time::Instant;
use wrone_foundation::{Result, WroneError};

/// Default budget for `SetGlobalEngine` followed by a confirmed
/// `GetGlobalEngine` (F-11). Recording must not start before this succeeds.
pub const ENGINE_SWITCH_TIMEOUT: Duration = Duration::from_millis(500);

/// Poll interval while waiting for IBus to report the new global engine.
const ENGINE_POLL_INTERVAL: Duration = Duration::from_millis(25);

pub const ENGINE_NAME: &str = "wrone";

/// Minimal IBus daemon surface needed for engine switching. The trait keeps
/// the gate testable without a live session bus.
#[async_trait]
pub trait IbusEngineControl: Send + Sync {
    async fn set_global_engine(&self, name: &str) -> Result<()>;
    async fn get_global_engine(&self) -> Result<String>;
}

/// `SetGlobalEngine`, then poll `GetGlobalEngine` until it confirms the
/// requested engine or the budget expires. A timeout means the caller must not
/// start recording (F-11).
pub async fn activate_engine(
    control: &dyn IbusEngineControl,
    engine: &str,
    timeout: Duration,
) -> Result<()> {
    control.set_global_engine(engine).await?;

    let deadline = Instant::now() + timeout;
    loop {
        match control.get_global_engine().await {
            Ok(current) if current == engine => return Ok(()),
            Ok(current) => {
                tracing::debug!(
                    current,
                    requested = engine,
                    "waiting for IBus engine switch"
                );
            }
            Err(err) => {
                tracing::debug!(error = %err, "GetGlobalEngine failed; retrying until the budget expires");
            }
        }

        if Instant::now() >= deadline {
            return Err(WroneError::Timeout(format!(
                "IBus did not activate engine '{engine}' within {} ms",
                timeout.as_millis()
            )));
        }
        tokio::time::sleep(ENGINE_POLL_INTERVAL).await;
    }
}

#[zbus::proxy(
    interface = "org.freedesktop.IBus",
    default_service = "org.freedesktop.IBus",
    default_path = "/org/freedesktop/IBus"
)]
trait IbusDaemon {
    fn set_global_engine(&self, name: &str) -> zbus::Result<()>;
    /// IBus returns an `IBusEngineDesc` wrapped in a D-Bus variant.
    fn get_global_engine(&self) -> zbus::Result<zbus::zvariant::OwnedValue>;
}

/// Locate the address of the IBus private message bus.
///
/// IBus 1.5.34 does not expose `SetGlobalEngine`/`GetGlobalEngine` on the
/// session bus; it runs its own bus and publishes the address in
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
/// field (the unique engine name) is needed for the activation gate.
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

/// Real IBus implementation over the private bus. A proxy is created per call
/// because engine switching is infrequent and this keeps the connection
/// object `'static`.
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
}

#[async_trait]
impl IbusEngineControl for ZbusIbusControl {
    async fn set_global_engine(&self, name: &str) -> Result<()> {
        self.proxy()
            .await?
            .set_global_engine(name)
            .await
            .map_err(|err| WroneError::Ipc(format!("SetGlobalEngine failed: {err}")))
    }

    async fn get_global_engine(&self) -> Result<String> {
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
    use parking_lot::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Instant as StdInstant;

    pub(crate) struct FakeIbus {
        current: Mutex<String>,
        ignore_set: bool,
        set_calls: AtomicUsize,
    }

    impl FakeIbus {
        pub(crate) fn new(current: &str, ignore_set: bool) -> Self {
            Self {
                current: Mutex::new(current.to_string()),
                ignore_set,
                set_calls: AtomicUsize::new(0),
            }
        }

        pub(crate) fn set_calls(&self) -> usize {
            self.set_calls.load(Ordering::SeqCst)
        }
    }

    #[async_trait]
    impl IbusEngineControl for FakeIbus {
        async fn set_global_engine(&self, name: &str) -> Result<()> {
            self.set_calls.fetch_add(1, Ordering::SeqCst);
            if !self.ignore_set {
                *self.current.lock() = name.to_string();
            }
            Ok(())
        }

        async fn get_global_engine(&self) -> Result<String> {
            Ok(self.current.lock().clone())
        }
    }

    #[tokio::test]
    async fn live_ibus_round_trip_when_configured() {
        if std::env::var("WRONE_LIVE_IBUS").ok().as_deref() != Some("1") {
            return;
        }
        let control = ZbusIbusControl::connect().await.unwrap();
        let current = control.get_global_engine().await.unwrap();
        assert!(!current.is_empty());
        // Re-select the current engine: proves SetGlobalEngine works without
        // changing the developer's active input engine.
        control.set_global_engine(&current).await.unwrap();
        assert_eq!(control.get_global_engine().await.unwrap(), current);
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

    #[tokio::test]
    async fn successful_engine_switch_is_confirmed() {
        let ibus = FakeIbus::new("us", false);
        activate_engine(&ibus, ENGINE_NAME, ENGINE_SWITCH_TIMEOUT)
            .await
            .unwrap();
        assert_eq!(ibus.current.lock().as_str(), ENGINE_NAME);
        assert_eq!(ibus.set_calls(), 1);
    }

    #[tokio::test]
    async fn unconfirmed_switch_times_out() {
        let ibus = FakeIbus::new("us", true);
        let started = StdInstant::now();
        let err = activate_engine(&ibus, ENGINE_NAME, Duration::from_millis(100))
            .await
            .unwrap_err();
        let elapsed = started.elapsed();
        assert!(matches!(err, WroneError::Timeout(_)));
        assert!(
            elapsed < Duration::from_millis(300),
            "engine gate took {elapsed:?}"
        );
        assert_eq!(ibus.set_calls(), 1);
    }
}
