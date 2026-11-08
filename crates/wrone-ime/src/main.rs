//! `wrone-ibus`: the IBus engine process.
//!
//! It owns the `org.freedesktop.IBus.wrone` name on the IBus private bus,
//! exports a factory that creates one engine object per `CreateEngine` call,
//! and mirrors daemon events as preedit/commit signals. All IPC lives on a
//! separate task (F-04).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, bail};
use wrone_foundation::paths::WronePaths;
use wrone_ime::{EngineCore, bus, ipc, service};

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

    let socket = match args.socket {
        Some(path) => path,
        None => WronePaths::discover()?.socket_path(),
    };

    let core = Arc::new(Mutex::new(EngineCore::new()));
    let (commands, command_rx) = tokio::sync::mpsc::unbounded_channel();
    let (effects, effect_rx) = tokio::sync::mpsc::unbounded_channel();

    // Export the factory before owning the well-known name so no early
    // `CreateEngine` call can race the interface setup.
    service::register(&connection, Arc::clone(&core), commands, effects.clone()).await?;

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
