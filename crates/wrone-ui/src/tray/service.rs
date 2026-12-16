//! Tray process wiring: exports the StatusNotifierItem and DBusMenu objects,
//! registers with the watcher and keeps the icon in sync with daemon events.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use tokio::sync::mpsc;
use wrone_foundation::i18n::{gettext, gettext_args};
use wrone_foundation::ipc::Response;
use zbus::fdo::{RequestNameFlags, RequestNameReply};
use zbus::object_server::ObjectServer;
use zbus::{Connection, connection};

use super::ipc::{TrayEvent, TrayIpc};
use super::menu::{DbusMenu, MENU_PATH, MenuAction};
use super::sni::{
    Registration, SNI_PATH, StatusNotifierItem, TrayState, bus_name, publish_status,
    register_with_watcher,
};
use super::status::TrayStatus;

/// Run until the tray is asked to quit (menu or Ctrl-C).
pub async fn run(socket_path: PathBuf, config_path: PathBuf) -> Result<()> {
    let (action_tx, mut action_rx) = mpsc::unbounded_channel();
    let (event_tx, mut event_rx) = mpsc::unbounded_channel();

    let connection = connection::Builder::session()
        .with_context(|| gettext("cannot connect to the session bus"))?
        .build()
        .await
        .with_context(|| gettext("cannot connect to the session bus"))?;
    let (item, tray_state) = StatusNotifierItem::new(action_tx.clone());
    let menu = DbusMenu::new(action_tx);
    let server = connection.object_server();
    export(server, SNI_PATH, item).await?;
    export(server, MENU_PATH, menu).await?;
    // Request the name only after the objects exist, so a host can never call
    // a half-registered item.
    let service = claim_bus_name(&connection).await?;

    match register_with_watcher(&connection, &service).await? {
        Registration::Registered => {
            tracing::info!(service = %service, "registered with org.kde.StatusNotifierWatcher");
        }
        Registration::WatcherUnavailable => {
            tracing::warn!(
                "org.kde.StatusNotifierWatcher is not available; the tray icon stays hidden \
                 (install the Ubuntu AppIndicator extension to show it)"
            );
        }
    }

    let ipc = TrayIpc::new(socket_path);
    let event_task = {
        let ipc = ipc.clone();
        tokio::spawn(async move { ipc.run_event_loop(event_tx).await })
    };

    apply_status(&connection, &tray_state, TrayStatus::Idle).await;
    loop {
        tokio::select! {
            action = action_rx.recv() => {
                match action {
                    Some(MenuAction::Quit) => {
                        tracing::info!("tray quit requested");
                        break;
                    }
                    Some(MenuAction::Settings) => open_settings(&config_path),
                    Some(action) => handle_action(&ipc, action).await,
                    None => break,
                }
            }
            event = event_rx.recv() => {
                match event {
                    Some(TrayEvent::Connected) => {
                        tracing::debug!("tray event stream connected");
                    }
                    Some(TrayEvent::State(pipeline_state)) => {
                        apply_status(
                            &connection,
                            &tray_state,
                            TrayStatus::from_pipeline(pipeline_state),
                        )
                        .await;
                    }
                    Some(TrayEvent::Disconnected(reason)) => {
                        tracing::warn!(reason = %reason, "wrone daemon is unreachable");
                        apply_status(&connection, &tray_state, TrayStatus::Error).await;
                    }
                    None => break,
                }
            }
            signal = tokio::signal::ctrl_c() => {
                if let Err(err) = signal {
                    tracing::warn!(error = %err, "cannot listen for Ctrl-C");
                }
                break;
            }
        }
    }

    event_task.abort();
    Ok(())
}

async fn export<T>(server: &ObjectServer, path: &str, iface: T) -> Result<()>
where
    T: zbus::object_server::Interface,
{
    server
        .at(path, iface)
        .await
        .map(|_| ())
        .with_context(|| gettext_args("cannot export a D-Bus object at {path}", &[("path", path)]))
}

/// Claim `org.kde.StatusNotifierItem-<pid>-<n>`. The suffix keeps a second
/// tray instance from silently replacing the first one.
async fn claim_bus_name(connection: &Connection) -> Result<String> {
    let pid = std::process::id();
    for suffix in 1..=16u32 {
        let candidate = bus_name(pid, suffix);
        let reply = connection
            .request_name_with_flags(candidate.as_str(), RequestNameFlags::DoNotQueue.into())
            .await
            .with_context(|| {
                gettext_args(
                    "cannot request the bus name {candidate}",
                    &[("candidate", &candidate)],
                )
            })?;
        if matches!(
            reply,
            RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner
        ) {
            return Ok(candidate);
        }
    }
    let pid = pid.to_string();
    bail!(
        "{}",
        gettext_args(
            "cannot own a StatusNotifierItem bus name for pid {pid}",
            &[("pid", &pid)],
        )
    )
}

async fn handle_action(ipc: &TrayIpc, action: MenuAction) {
    let Some(request) = action.request() else {
        return;
    };
    match ipc.request_once(request).await {
        Ok(Response::Ok) => tracing::info!(action = action.label(), "tray action accepted"),
        Ok(Response::Error { code, .. }) => {
            // Never log the daemon message verbatim: future errors may embed
            // transcript or prompt content (F-03). The user still gets a
            // visible, content-free notification (W-037).
            tracing::warn!(action = action.label(), code, "tray action rejected");
            notify_user(action_failure_message(action, true));
        }
        Ok(_) => {
            tracing::warn!(action = action.label(), "unexpected tray action response");
            notify_user(action_failure_message(action, true));
        }
        Err(err) => {
            tracing::warn!(action = action.label(), error = %err, "tray action failed");
            notify_user(action_failure_message(action, false));
        }
    }
}

/// User-facing text for a rejected action. It never echoes the daemon message,
/// which may contain transcript or prompt content (F-03).
fn action_failure_message(action: MenuAction, daemon_reachable: bool) -> String {
    if !daemon_reachable {
        return gettext(
            "Wrone daemon is not reachable. Start it with: systemctl --user start wrone-daemon",
        );
    }
    match action {
        MenuAction::SpeakLastTranscript => {
            gettext("No committed transcript is available yet. Finish a dictation, then try again.")
        }
        MenuAction::StopSpeaking => {
            gettext("Playback could not be stopped. Check the Wrone log for details.")
        }
        MenuAction::Settings | MenuAction::Quit => gettext("Wrone could not complete that action."),
    }
}

fn open_settings(config_path: &Path) {
    let binary = settings_binary();
    match tokio::process::Command::new(&binary)
        .arg("--config")
        .arg(config_path)
        .spawn()
    {
        Ok(mut child) => {
            let binary = binary.clone();
            let config_path = config_path.to_path_buf();
            tokio::spawn(async move {
                match child.wait().await {
                    Ok(status) if status.success() => tracing::debug!(
                        binary = %binary.display(),
                        "settings window closed"
                    ),
                    Ok(status) => {
                        tracing::warn!(
                            binary = %binary.display(),
                            status = %status,
                            "settings window exited with an error"
                        );
                        let status = status.to_string();
                        notify_settings_unavailable(
                            &config_path,
                            &gettext_args(
                                "wrone-settings exited with {status}",
                                &[("status", &status)],
                            ),
                        );
                    }
                    Err(err) => tracing::warn!(error = %err, "cannot wait for wrone-settings"),
                }
            });
        }
        Err(err) => {
            tracing::warn!(
                binary = %binary.display(),
                error = %err,
                "cannot launch the settings window; falling back to a notification"
            );
            let binary = binary.display().to_string();
            let err = err.to_string();
            notify_settings_unavailable(
                config_path,
                &gettext_args(
                    "cannot launch {binary}: {err}",
                    &[("binary", &binary), ("err", &err)],
                ),
            );
        }
    }
}

/// Prefer the `wrone-settings` binary installed next to the tray, so a source
/// checkout or a user-local install never picks up a stale system copy.
fn sibling_settings(current_exe: &Path) -> Option<PathBuf> {
    let candidate = current_exe.parent()?.join("wrone-settings");
    candidate.is_file().then_some(candidate)
}

fn settings_binary() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| sibling_settings(&exe))
        .unwrap_or_else(|| PathBuf::from("wrone-settings"))
}

fn notify_settings_unavailable(config_path: &Path, reason: &str) {
    let config_path = config_path.display().to_string();
    let message = gettext_args(
        "The settings window could not open ({reason}). Edit {config_path} instead.",
        &[("reason", reason), ("config_path", &config_path)],
    );
    notify_user(message);
}

/// Show a short, content-free notification. Failures stay at debug level so a
/// missing notification daemon never turns into a tray crash.
fn notify_user(message: impl AsRef<str>) {
    let message = message.as_ref();
    match tokio::process::Command::new("notify-send")
        .args(["Wrone", message])
        .spawn()
    {
        Ok(mut child) => {
            tokio::spawn(async move {
                let _ = child.wait().await;
            });
        }
        Err(err) => tracing::debug!(error = %err, "notify-send is unavailable"),
    }
}

async fn apply_status(connection: &Connection, state: &TrayState, status: TrayStatus) {
    if let Err(err) = publish_status(connection, state, status).await {
        tracing::warn!(error = %err, status = status.label(), "cannot publish tray status");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_and_quit_are_local_actions() {
        assert_eq!(MenuAction::Settings.request(), None);
        assert_eq!(MenuAction::Quit.request(), None);
    }

    #[test]
    fn every_remote_action_has_a_request() {
        for action in [MenuAction::SpeakLastTranscript, MenuAction::StopSpeaking] {
            assert!(action.request().is_some(), "{action:?}");
        }
    }

    #[test]
    fn rejected_actions_have_visible_content_free_messages() {
        for reachable in [true, false] {
            for action in [MenuAction::SpeakLastTranscript, MenuAction::StopSpeaking] {
                assert!(
                    !action_failure_message(action, reachable).is_empty(),
                    "{action:?}"
                );
            }
        }
        assert!(
            action_failure_message(MenuAction::SpeakLastTranscript, false)
                .contains("not reachable")
        );
        assert!(
            action_failure_message(MenuAction::SpeakLastTranscript, true).contains("transcript")
        );
        assert!(!action_failure_message(MenuAction::StopSpeaking, true).contains("transcript"));
    }

    #[test]
    fn settings_binary_prefers_the_tray_sibling() {
        let dir = tempfile::tempdir().unwrap();
        let tray = dir.path().join("wrone-tray");
        let settings = dir.path().join("wrone-settings");
        std::fs::write(&tray, b"").unwrap();
        std::fs::write(&settings, b"").unwrap();
        assert_eq!(sibling_settings(&tray), Some(settings));
    }

    #[test]
    fn missing_settings_sibling_falls_back_to_path() {
        let dir = tempfile::tempdir().unwrap();
        let tray = dir.path().join("wrone-tray");
        std::fs::write(&tray, b"").unwrap();
        assert_eq!(sibling_settings(&tray), None);
    }
}
