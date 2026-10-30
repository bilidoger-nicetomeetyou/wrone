#![forbid(unsafe_code)]

//! Settings and tray frontend.
//!
//! GTK4/libadwaita development headers are intentionally not required for the
//! default workspace build. W-016 adds the optional `gui` feature once a local
//! sysroot or installed dev packages are available; the tray and settings IPC
//! client can be developed headlessly first (F-09).

use wrone_foundation::{Result, WroneError};

pub fn run() -> Result<()> {
    Err(WroneError::Unsupported(
        "GTK frontend is not built in this configuration; use wrone-cli for now (W-016)".into(),
    ))
}
