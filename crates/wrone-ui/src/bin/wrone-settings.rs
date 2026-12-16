#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use wrone_foundation::i18n::{gettext, gettext_args};
use wrone_foundation::paths::WronePaths;
use wrone_ui::settings::{SettingsOptions, run};

fn main() -> ExitCode {
    let paths = match WronePaths::discover() {
        Ok(paths) => paths,
        Err(err) => {
            eprintln!("wrone-settings: {err}");
            return ExitCode::FAILURE;
        }
    };
    let parsed = match Options::parse(std::env::args().skip(1), paths.config_file()) {
        Ok(parsed) => parsed,
        Err(message) => {
            eprintln!("wrone-settings: {message}");
            eprintln!("{}", gettext("try `wrone-settings --help`"));
            return ExitCode::from(2);
        }
    };
    let options = match parsed {
        ParseResult::Run(options) => options,
        ParseResult::Help => {
            print_help();
            return ExitCode::SUCCESS;
        }
        ParseResult::Version => {
            println!("wrone-settings {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
    };

    wrone_foundation::logging::init(options.debug);
    let socket_path = options.socket_path(&paths.config_file(), &paths.socket_path());
    let result = run(SettingsOptions {
        config_path: options.config,
        socket_path,
        smoke_test: options.smoke_test,
        debug: options.debug,
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("wrone-settings: {err}");
            ExitCode::FAILURE
        }
    }
}

#[derive(Debug)]
struct Options {
    config: PathBuf,
    /// Explicit `--socket`. When absent, the default daemon socket is used
    /// only if the window edits the default configuration file (C1).
    socket: Option<PathBuf>,
    smoke_test: bool,
    debug: bool,
}

#[derive(Debug)]
enum ParseResult {
    Run(Options),
    Help,
    Version,
}

impl Options {
    fn parse(
        mut args: impl Iterator<Item = String>,
        default_config: PathBuf,
    ) -> Result<ParseResult, String> {
        let mut config = default_config;
        let mut socket = None;
        let mut smoke_test = false;
        let mut debug = false;

        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--help" | "-h" => return Ok(ParseResult::Help),
                "--version" | "-V" => return Ok(ParseResult::Version),
                "--debug" => debug = true,
                "--smoke-test" => smoke_test = true,
                "--config" => {
                    config = PathBuf::from(
                        args.next()
                            .ok_or_else(|| gettext("--config needs a path"))?,
                    );
                }
                "--socket" => {
                    socket = Some(PathBuf::from(
                        args.next()
                            .ok_or_else(|| gettext("--socket needs a path"))?,
                    ));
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
        Ok(ParseResult::Run(Options {
            config,
            socket,
            smoke_test,
            debug,
        }))
    }

    /// Resolve the daemon socket this window may talk to.
    ///
    /// A custom `--config` belongs to a daemon started with the same
    /// `--config`; its socket is not discoverable today, so the window must
    /// not silently send `SetConfig` to the default daemon (which would write
    /// a different file). Such a window is offline-only unless `--socket`
    /// names the matching daemon.
    fn socket_path(&self, default_config: &Path, default_socket: &Path) -> Option<PathBuf> {
        if let Some(socket) = &self.socket {
            return Some(socket.clone());
        }
        (self.config == default_config).then(|| default_socket.to_path_buf())
    }
}

fn print_help() {
    for line in [
        "wrone-settings — GTK4/libadwaita settings window for Wrone",
        "",
        "Usage: wrone-settings [--config PATH] [--socket PATH] [--smoke-test] [--debug]",
        "",
        "  --config PATH  configuration file to edit (default: $XDG_CONFIG_HOME/wrone/config.toml)",
        "  --socket PATH  daemon socket to send SetConfig to (default: the socket belonging to\n                 the default configuration; a custom --config is offline-only)",
        "  --smoke-test   open the window, verify it is mapped, then quit (CI)",
        "  --debug        enable verbose logging",
        "  --version      print the version and exit",
    ] {
        if line.is_empty() {
            println!();
        } else {
            println!("{}", gettext(line));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default_path() -> PathBuf {
        PathBuf::from("/tmp/wrone-test/config.toml")
    }

    fn run_options(result: ParseResult) -> Options {
        match result {
            ParseResult::Run(options) => options,
            other => panic!("expected options, got {other:?}"),
        }
    }

    #[test]
    fn parses_config_and_flags() {
        let options = run_options(
            Options::parse(
                ["--config", "/tmp/custom.toml", "--smoke-test", "--debug"]
                    .into_iter()
                    .map(String::from),
                default_path(),
            )
            .unwrap(),
        );
        assert_eq!(options.config, PathBuf::from("/tmp/custom.toml"));
        assert!(options.smoke_test);
        assert!(options.debug);
    }

    #[test]
    fn custom_config_does_not_use_the_default_daemon_socket() {
        let default_config = default_path();
        let default_socket = PathBuf::from("/tmp/wrone-test/runtime/daemon.sock");
        let options = run_options(
            Options::parse(
                ["--config", "/tmp/custom.toml"]
                    .into_iter()
                    .map(String::from),
                default_config.clone(),
            )
            .unwrap(),
        );

        assert_eq!(
            options.socket_path(&default_config, &default_socket),
            None,
            "a custom config must not silently write through the default daemon"
        );

        let default =
            run_options(Options::parse(std::iter::empty(), default_config.clone()).unwrap());
        assert_eq!(
            default.socket_path(&default_config, &default_socket),
            Some(default_socket.clone())
        );

        let explicit = run_options(
            Options::parse(
                [
                    "--config",
                    "/tmp/custom.toml",
                    "--socket",
                    "/tmp/custom.sock",
                ]
                .into_iter()
                .map(String::from),
                default_config.clone(),
            )
            .unwrap(),
        );
        assert_eq!(
            explicit.socket_path(&default_config, &default_socket),
            Some(PathBuf::from("/tmp/custom.sock"))
        );
    }

    #[test]
    fn uses_the_default_config_path() {
        let options = run_options(Options::parse(std::iter::empty(), default_path()).unwrap());
        assert_eq!(options.config, default_path());
        assert!(!options.smoke_test);
        assert!(!options.debug);
    }

    #[test]
    fn help_and_version_stop_parsing() {
        assert!(matches!(
            Options::parse(["--help".to_string()].into_iter(), default_path()).unwrap(),
            ParseResult::Help
        ));
        assert!(matches!(
            Options::parse(["--version".to_string()].into_iter(), default_path()).unwrap(),
            ParseResult::Version
        ));
    }

    #[test]
    fn rejects_unknown_arguments_and_missing_values() {
        let err = Options::parse(["nope".to_string()].into_iter(), default_path()).unwrap_err();
        assert!(err.contains("unknown argument"), "{err}");
        let err = Options::parse(["--config".to_string()].into_iter(), default_path()).unwrap_err();
        assert!(err.contains("needs a path"), "{err}");
        let err = Options::parse(["--socket".to_string()].into_iter(), default_path()).unwrap_err();
        assert!(err.contains("needs a path"), "{err}");
    }
}
