#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::process::ExitCode;

use wrone_foundation::i18n::{gettext, gettext_args};
use wrone_foundation::paths::WronePaths;

fn main() -> ExitCode {
    let options = match Options::parse(std::env::args().skip(1)) {
        Ok(Some(options)) => options,
        Ok(None) => {
            print_help();
            return ExitCode::SUCCESS;
        }
        Err(message) => {
            eprintln!("wrone-tray: {message}");
            eprintln!("{}", gettext("try `wrone-tray --help`"));
            return ExitCode::from(2);
        }
    };

    wrone_foundation::logging::init(options.debug);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("cannot build the tokio runtime");

    match runtime.block_on(wrone_ui::tray::run(options.socket, options.config)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("wrone-tray: {err:#}");
            ExitCode::FAILURE
        }
    }
}

#[derive(Debug)]
struct Options {
    socket: PathBuf,
    config: PathBuf,
    debug: bool,
}

impl Options {
    fn parse(mut args: impl Iterator<Item = String>) -> Result<Option<Self>, String> {
        let paths = WronePaths::discover().map_err(|err| err.to_string())?;
        let mut socket = paths.socket_path();
        let mut config = paths.config_file();
        let mut debug = false;

        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--help" | "-h" => return Ok(None),
                "--debug" => debug = true,
                "--socket" => {
                    socket = PathBuf::from(
                        args.next()
                            .ok_or_else(|| gettext("--socket needs a path"))?,
                    );
                }
                "--config" => {
                    config = PathBuf::from(
                        args.next()
                            .ok_or_else(|| gettext("--config needs a path"))?,
                    );
                }
                other => {
                    let other = format!("{other:?}");
                    return Err(gettext_args(
                        "unknown argument {other}",
                        &[("other", &other)],
                    ));
                }
            }
        }
        Ok(Some(Self {
            socket,
            config,
            debug,
        }))
    }
}

fn print_help() {
    for line in [
        "wrone-tray — StatusNotifierItem tray for the Wrone dictation daemon",
        "",
        "Usage: wrone-tray [--socket PATH] [--config PATH] [--debug]",
        "",
        "  --socket PATH  daemon Unix socket (default: $XDG_RUNTIME_DIR/wrone/daemon.sock)",
        "  --config PATH  configuration file shown by the Settings menu item",
        "  --debug        enable verbose logging",
    ] {
        if line.is_empty() {
            println!();
        } else {
            println!("{}", gettext(line));
        }
    }
}
