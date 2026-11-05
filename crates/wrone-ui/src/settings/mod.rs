//! Settings window and the pure draft model behind it.

use std::path::PathBuf;

use wrone_foundation::Result;
#[cfg(not(feature = "gui"))]
use wrone_foundation::WroneError;

pub mod form;

pub use form::SettingsDraft;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsOptions {
    pub config_path: PathBuf,
    /// Open the window, wait for the first frame, and quit. Used by the
    /// headless CI smoke test; never intended for interactive use.
    pub smoke_test: bool,
    pub debug: bool,
}

/// Open the settings window with the user's default configuration path.
#[cfg(feature = "gui")]
pub fn run_default() -> Result<()> {
    let paths = wrone_foundation::paths::WronePaths::discover()?;
    run(SettingsOptions {
        config_path: paths.config_file(),
        smoke_test: false,
        debug: false,
    })
}

#[cfg(feature = "gui")]
pub fn run(options: SettingsOptions) -> Result<()> {
    gtk_ui::run(options)
}

#[cfg(not(feature = "gui"))]
pub fn run(_options: SettingsOptions) -> Result<()> {
    Err(WroneError::Unsupported(
        "the GTK settings window is not built in this configuration; install or build \
         `wrone-settings` with --features gui, or use `wrone config`"
            .into(),
    ))
}

#[cfg(feature = "gui")]
mod gtk_ui;

#[cfg(all(test, not(feature = "gui")))]
mod tests {
    use super::*;

    #[test]
    fn headless_settings_run_explains_the_missing_gui() {
        let err = run(SettingsOptions {
            config_path: PathBuf::from("/tmp/wrone-settings-test.toml"),
            smoke_test: false,
            debug: false,
        })
        .unwrap_err()
        .to_string();
        assert!(err.contains("wrone-settings"), "{err}");
        assert!(err.contains("wrone config"), "{err}");
    }
}
