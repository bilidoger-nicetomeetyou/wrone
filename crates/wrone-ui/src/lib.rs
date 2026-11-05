#![forbid(unsafe_code)]

//! Settings and tray frontend.
//!
//! GTK4/libadwaita development headers are intentionally not required for the
//! default workspace build. The headless settings surface remains available as
//! `wrone config`; the real settings window is the `wrone-settings` binary
//! behind the optional `gui` feature (W-022). The tray and its IPC client stay
//! buildable without system headers (F-09).

use wrone_foundation::Result;
#[cfg(not(feature = "gui"))]
use wrone_foundation::WroneError;

pub mod settings;
pub mod tray;

/// Whether this build was compiled with the GTK settings window.
pub const GUI_FEATURE: bool = cfg!(feature = "gui");

/// Open the settings window (GUI builds) or explain how to get it.
pub fn run() -> Result<()> {
    #[cfg(feature = "gui")]
    {
        settings::run_default()
    }
    #[cfg(not(feature = "gui"))]
    {
        let _ = GUI_FEATURE;
        Err(WroneError::Unsupported(
            "the GTK settings window is not built in this configuration; use `wrone config` \
             or install/build `wrone-settings` with --features gui"
                .into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(feature = "gui"))]
    #[test]
    fn headless_frontend_explains_the_gtk_gap() {
        let err = run().unwrap_err().to_string();
        assert!(err.contains("GTK"), "{err}");
        assert!(err.contains("wrone-settings"), "{err}");
        assert!(err.contains("wrone config"), "{err}");
    }

    #[test]
    fn gui_feature_flag_matches_the_build_configuration() {
        assert_eq!(GUI_FEATURE, cfg!(feature = "gui"));
    }
}
