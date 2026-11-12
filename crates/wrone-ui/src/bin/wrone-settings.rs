#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::process::ExitCode;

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
            eprintln!("try `wrone-settings --help`");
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
    let result = run(SettingsOptions {
        config_path: options.config,
        socket_path: Some(paths.socket_path()),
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
                            .ok_or_else(|| "--config needs a path".to_string())?,
                    );
                }
                other => return Err(format!("unknown argument {other:?}")),
            }
        }
        Ok(ParseResult::Run(Options {
            config,
            smoke_test,
            debug,
        }))
    }
}

fn print_help() {
    println!("wrone-settings — GTK4/libadwaita settings window for Wrone");
    println!();
    println!("Usage: wrone-settings [--config PATH] [--smoke-test] [--debug]");
    println!();
    println!(
        "  --config PATH  configuration file to edit (default: $XDG_CONFIG_HOME/wrone/config.toml)"
    );
    println!("  --smoke-test   open the window, verify it is mapped, then quit (CI)");
    println!("  --debug        enable verbose logging");
    println!("  --version      print the version and exit");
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
    }
}
