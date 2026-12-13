//! Foreground-application resolution over AT-SPI.
//!
//! GNOME Wayland gives every application the same IBus client description
//! (`gnome-shell`), so `FocusInId` cannot tell the engine which program owns
//! the focused text field. The accessibility bus does expose it: the registry
//! lists every toolkit's application root and the active top-level window
//! carries `ATSPI_STATE_ACTIVE` (bit 1).
//!
//! The watcher polls the registry and publishes the app-root names into the
//! engine. This is a name-only read: no text, value or selection is queried.
//! When the bus is unavailable or no window is active the list is empty and
//! the engine fails closed. A switch to another app cancels an active
//! continuous session so audio never crosses applications.

use std::sync::{Arc, Mutex};

use tokio::sync::mpsc::UnboundedSender;
use tracing::{debug, info};
use zbus::zvariant::OwnedObjectPath;

use crate::{EngineCore, EngineEffect, EngineOutcome};
use wrone_foundation::ipc::Request;

pub const REGISTRY_BUS_NAME: &str = "org.a11y.atspi.Registry";
pub const REGISTRY_PATH: &str = "/org/a11y/atspi/accessible/root";

/// `ATSPI_STATE_ACTIVE` from the accessibility state bitfield.
const STATE_ACTIVE: u32 = 1 << 1;
const POLL_INTERVAL: std::time::Duration = std::time::Duration::from_millis(250);
/// A hung accessibility peer must not leave a stale foreground identity that
/// keeps a continuous session alive after an application switch.
const QUERY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);
const MAX_APPS: usize = 128;
const MAX_WINDOWS: usize = 32;

#[zbus::proxy(
    interface = "org.a11y.atspi.Accessible",
    default_service = "org.a11y.atspi.Registry",
    default_path = "/org/a11y/atspi/accessible/root"
)]
trait Accessible {
    fn get_children(&self) -> zbus::Result<Vec<(String, OwnedObjectPath)>>;
    fn get_state(&self) -> zbus::Result<Vec<u32>>;
    #[zbus(property)]
    fn name(&self) -> zbus::Result<String>;
}

/// True when the first state word has `ATSPI_STATE_ACTIVE` set.
fn is_active(states: &[u32]) -> bool {
    states.first().is_some_and(|bits| bits & STATE_ACTIVE != 0)
}

/// Resolve the accessibility bus address.
///
/// Applications inherit `AT_SPI_BUS_ADDRESS`; external clients ask the
/// session-bus registry daemon for it.
async fn bus_address() -> zbus::Result<String> {
    if let Ok(address) = std::env::var("AT_SPI_BUS_ADDRESS") {
        let address = address.trim().to_string();
        if !address.is_empty() {
            return Ok(address);
        }
    }
    let session = zbus::Connection::session().await?;
    let proxy = zbus::Proxy::new(&session, "org.a11y.Bus", "/org/a11y/bus", "org.a11y.Bus").await?;
    let reply = proxy.call_method("GetAddress", &()).await?;
    reply.body().deserialize::<String>()
}

async fn connect() -> zbus::Result<zbus::Connection> {
    let address = bus_address().await?;
    zbus::connection::Builder::address(address.as_str())?
        .build()
        .await
}

async fn accessible(
    connection: &zbus::Connection,
    destination: String,
    path: OwnedObjectPath,
) -> zbus::Result<AccessibleProxy<'static>> {
    AccessibleProxy::builder(connection)
        .destination(destination)?
        .path(path)?
        .build()
        .await
}

/// Names of every application that owns an active top-level window.
async fn focused_apps(connection: &zbus::Connection) -> zbus::Result<Vec<String>> {
    let registry = AccessibleProxy::new(connection).await?;
    let apps = registry.get_children().await?;
    let mut active = Vec::new();
    for (destination, path) in apps.into_iter().take(MAX_APPS) {
        let app = match accessible(connection, destination.clone(), path).await {
            Ok(app) => app,
            Err(err) => {
                debug!(%destination, error = %err, "AT-SPI app root is unavailable");
                continue;
            }
        };
        let name = match app.name().await {
            Ok(name) if !name.trim().is_empty() => name.trim().to_string(),
            _ => continue,
        };
        let windows = match app.get_children().await {
            Ok(windows) => windows,
            Err(err) => {
                debug!(%destination, app = %name, error = %err, "AT-SPI windows are unavailable");
                continue;
            }
        };
        for (window_destination, window_path) in windows.into_iter().take(MAX_WINDOWS) {
            // AT-SPI returns an empty bus name for children that live on the
            // same connection as their parent; use the app's destination
            // rather than asking zbus for an empty name.
            let window_destination = if window_destination.is_empty() {
                destination.clone()
            } else {
                window_destination
            };
            let window = match accessible(connection, window_destination, window_path).await {
                Ok(window) => window,
                Err(_) => continue,
            };
            if let Ok(states) = window.get_state().await
                && is_active(&states)
            {
                active.push(name.clone());
                break;
            }
        }
    }
    active.sort();
    active.dedup();
    Ok(active)
}

fn publish(
    core: &Arc<Mutex<EngineCore>>,
    commands: &UnboundedSender<Request>,
    effects: &UnboundedSender<EngineEffect>,
    apps: Vec<String>,
) {
    let outcome: EngineOutcome = match core.lock() {
        Ok(mut core) => core.set_environment_apps(apps),
        Err(poisoned) => poisoned.into_inner().set_environment_apps(apps),
    };
    for effect in outcome.effects {
        let _ = effects.send(effect);
    }
    if let Some(request) = outcome.request {
        let _ = commands.send(request);
    }
}

/// Spawn the background watcher. It reconnects forever and never blocks the
/// IBus thread: the engine reads the last published list under its own lock.
pub fn spawn(
    core: Arc<Mutex<EngineCore>>,
    commands: UnboundedSender<Request>,
    effects: UnboundedSender<EngineEffect>,
) {
    tokio::spawn(async move {
        let mut connection: Option<zbus::Connection> = None;
        let mut announced = false;
        loop {
            if connection.is_none() {
                match connect().await {
                    Ok(fresh) => {
                        connection = Some(fresh);
                        if !announced {
                            info!("AT-SPI watcher connected");
                            announced = true;
                        }
                    }
                    Err(err) => {
                        debug!(error = %err, "AT-SPI bus is unavailable; continuous dictation fails closed");
                    }
                }
            }
            if let Some(current) = &connection {
                match tokio::time::timeout(QUERY_TIMEOUT, focused_apps(current)).await {
                    Ok(Ok(apps)) => publish(&core, &commands, &effects, apps),
                    Ok(Err(err)) => {
                        debug!(error = %err, "AT-SPI query failed; clearing the app identity");
                        publish(&core, &commands, &effects, Vec::new());
                        connection = None;
                    }
                    Err(_) => {
                        debug!(
                            timeout_ms = QUERY_TIMEOUT.as_millis() as u64,
                            "AT-SPI query timed out; clearing the app identity"
                        );
                        publish(&core, &commands, &effects, Vec::new());
                        connection = None;
                    }
                }
            }
            tokio::time::sleep(POLL_INTERVAL).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_active_uses_bit_one_of_the_first_word() {
        assert!(is_active(&[0x4300_0002, 0]));
        assert!(!is_active(&[0x4300_0000, 0]));
        assert!(!is_active(&[]));
        // Higher bits must not be mistaken for ACTIVE.
        assert!(!is_active(&[1 << 8, 0]));
    }

    /// Manual acceptance check: needs a desktop session with AT-SPI.
    #[tokio::test]
    #[ignore = "requires a live AT-SPI session"]
    async fn live_registry_reports_the_active_application() {
        let connection = connect().await.expect("AT-SPI bus");
        let apps = focused_apps(&connection).await.expect("focused apps");
        eprintln!("focused apps: {apps:?}");
        assert!(!apps.is_empty(), "no active application was reported");
    }
}
