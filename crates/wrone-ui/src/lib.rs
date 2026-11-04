#![forbid(unsafe_code)]

//! Settings and tray frontend.
//!
//! GTK4/libadwaita development headers are intentionally not required for the
//! default workspace build. W-016 ships the headless settings surface as
//! `wrone config`, reserves the GTK page behind the optional `gui` feature and
//! keeps the tray/settings IPC client buildable without system headers (F-09).
//! The actual settings window is tracked as NOT_RUN until a follow-up card has
//! a local sysroot or the dev packages installed.

use wrone_foundation::{Result, WroneError};

pub mod tray;

/// Whether this build was compiled with the reserved GTK feature.
pub const GUI_FEATURE: bool = cfg!(feature = "gui");

pub fn run() -> Result<()> {
    let message = if GUI_FEATURE {
        "GTK4 headers are available, but the settings window is not implemented yet; \
         use `wrone config` (W-016, GUI recorded as NOT_RUN)"
    } else {
        "the GTK settings page is not built in this configuration; use `wrone config` \
         or rebuild with --features gui after installing libgtk-4-dev/libadwaita-1-dev (W-016)"
    };
    Err(WroneError::Unsupported(message.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headless_frontend_explains_the_gtk_gap() {
        let err = run().unwrap_err().to_string();
        assert!(err.contains("GTK"), "{err}");
        assert!(err.contains("wrone config"), "{err}");
    }

    #[test]
    fn gui_feature_flag_matches_the_build_configuration() {
        assert_eq!(GUI_FEATURE, cfg!(feature = "gui"));
    }
}
