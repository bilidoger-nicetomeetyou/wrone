//! `wrone-ibus`: the IBus engine process.
//!
//! It owns the `org.freedesktop.IBus.wrone` name on the IBus private bus,
//! exports a factory that creates one engine object per `CreateEngine` call,
//! and mirrors daemon events as preedit/commit signals. All IPC lives on a
//! separate task (F-04).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use wrone_foundation::config::WroneConfig;
use wrone_foundation::paths::WronePaths;
use wrone_ime::{EngineCore, ImePolicy, bus, ipc, service};

struct Args {
    socket: Option<PathBuf>,
    no_ipc: bool,
    debug: bool,
}

impl Args {
    fn parse() -> Result<Self> {
        let mut args = Args {
            socket: None,
            no_ipc: false,
            debug: false,
        };
        let mut iter = std::env::args().skip(1);
        while let Some(arg) = iter.next() {
            match arg.as_str() {
                "--ibus" => {}
                "--no-ipc" => args.no_ipc = true,
                "--debug" => args.debug = true,
                "--socket" => {
                    let value = iter
                        .next()
                        .context("--socket requires a path to the daemon Unix socket")?;
                    args.socket = Some(PathBuf::from(value));
                }
                "-h" | "--help" => {
                    println!(
                        "usage: wrone-ibus [--ibus] [--socket PATH] [--no-ipc] [--debug]\n\
                         \n\
                         --ibus      accepted for IBus component compatibility\n\
                         --socket    override the daemon Unix socket path\n\
                         --no-ipc    run the engine without a daemon connection (diagnostics)\n\
                         --debug     verbose logging"
                    );
                    std::process::exit(0);
                }
                other => bail!("unknown argument: {other} (try --help)"),
            }
        }
        Ok(args)
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let args = Args::parse()?;
    wrone_foundation::logging::init(args.debug);

    let connection = bus::connect().await?;

    let paths = WronePaths::discover()?;
    let socket = match args.socket {
        Some(path) => path,
        None => paths.socket_path(),
    };
    let config_path = paths.config_file();

    let core = Arc::new(Mutex::new(EngineCore::with_policy(
        load_ime_policy(&config_path).await,
    )));
    spawn_policy_watch(Arc::clone(&core), config_path);
    let (commands, command_rx) = tokio::sync::mpsc::unbounded_channel();
    let (effects, effect_rx) = tokio::sync::mpsc::unbounded_channel();

    // Export the factory before owning the well-known name so no early
    // `CreateEngine` call can race the interface setup.
    service::register(
        &connection,
        Arc::clone(&core),
        commands.clone(),
        effects.clone(),
    )
    .await?;

    let reply = connection
        .request_name_with_flags(
            bus::ENGINE_BUS_NAME,
            zbus::fdo::RequestNameFlags::ReplaceExisting | zbus::fdo::RequestNameFlags::DoNotQueue,
        )
        .await
        .with_context(|| format!("cannot own {}", bus::ENGINE_BUS_NAME))?;
    if !matches!(
        reply,
        zbus::fdo::RequestNameReply::PrimaryOwner | zbus::fdo::RequestNameReply::AlreadyOwner
    ) {
        bail!(
            "IBus engine name {} is already owned ({reply}); another wrone-ibus may be running",
            bus::ENGINE_BUS_NAME
        );
    }

    tokio::spawn(service::emit_effects(
        effect_rx,
        connection.clone(),
        Arc::clone(&core),
    ));
    // Resolve the foreground app over AT-SPI. Without it, GNOME Wayland only
    // reports `gnome-shell` and the continuous allowlist fails closed.
    wrone_ime::atspi::spawn(Arc::clone(&core), commands.clone(), effects.clone());
    if args.no_ipc {
        drop(command_rx);
        tracing::warn!("running without IPC; dictation commands will not reach the daemon");
    } else {
        tokio::spawn(ipc::run(socket.clone(), core, command_rx, effects));
    }

    eprintln!(
        "wrone-ibus: engine '{}' ready on {} (socket: {})",
        wrone_ime::ENGINE_NAME,
        bus::ENGINE_BUS_NAME,
        socket.display()
    );

    tokio::select! {
        _ = tokio::signal::ctrl_c() => {
            tracing::info!("stopping wrone-ibus");
        }
        _ = connection.closed() => {
            tracing::warn!("IBus private bus connection closed");
        }
    }
    Ok(())
}

fn policy_from_config(config: &WroneConfig) -> ImePolicy {
    ImePolicy::from_config(config)
}

async fn load_ime_policy(path: &Path) -> ImePolicy {
    let path = path.to_path_buf();
    match tokio::task::spawn_blocking(move || WroneConfig::load_or_default(&path)).await {
        Ok(Ok(config)) => policy_from_config(&config),
        Ok(Err(err)) => {
            tracing::warn!(error = %err, "wrone-ibus: cannot read config; using default IME policy");
            ImePolicy::default()
        }
        Err(err) => {
            tracing::warn!(error = %err, "wrone-ibus: config reader failed; using default IME policy");
            ImePolicy::default()
        }
    }
}

/// Poll the config file's metadata so `wrone config set ime.*` takes effect
/// without restarting IBus. The engine never parses the file unless its size
/// or mtime changed.
fn spawn_policy_watch(core: Arc<Mutex<EngineCore>>, path: PathBuf) {
    tokio::spawn(async move {
        let mut last = file_stamp(&path).await;
        loop {
            tokio::time::sleep(Duration::from_secs(2)).await;
            let stamp = file_stamp(&path).await;
            if stamp == last {
                continue;
            }
            last = stamp;
            let policy = load_ime_policy(&path).await;
            let hotkey = policy.hotkey_letter;
            let apps = policy.continuous_apps.len();
            match core.lock() {
                Ok(mut core) => {
                    core.set_policy(policy);
                    tracing::info!(
                        hotkey = %hotkey,
                        apps,
                        "IME policy reloaded from config"
                    );
                }
                Err(_) => return,
            }
        }
    });
}

async fn file_stamp(path: &Path) -> Option<(u128, u64)> {
    let meta = tokio::fs::metadata(path).await.ok()?;
    let modified = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    Some((modified.as_nanos(), meta.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_mapping_uses_config_values() {
        let mut config = WroneConfig::default();
        let policy = policy_from_config(&config);
        assert_eq!(policy.hotkey_letter, 'r');
        assert!(
            policy
                .continuous_apps
                .iter()
                .any(|app| app == "thunderbird")
        );

        config.ime.continuous_hotkey = "Super+Alt+Q".into();
        config.ime.continuous_apps = vec!["firefox".into()];
        let policy = policy_from_config(&config);
        assert_eq!(policy.hotkey_letter, 'q');
        assert_eq!(policy.continuous_apps, vec!["firefox".to_string()]);
    }
}
