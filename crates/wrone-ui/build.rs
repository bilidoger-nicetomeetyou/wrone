//! Build-time probe for the reserved GTK4/libadwaita settings page (W-016).
//!
//! The default workspace build never links GTK. Enabling `--features gui`
//! requires the development headers; when they are absent this script fails
//! the build with an actionable message instead of a linker error.

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=PKG_CONFIG_PATH");
    println!("cargo:rerun-if-env-changed=GTK4_INCLUDE_DIR");
    println!("cargo:rerun-if-env-changed=LIBADWAITA_INCLUDE_DIR");

    if std::env::var_os("CARGO_FEATURE_GUI").is_none() {
        return;
    }

    if !headers_available() {
        panic!(
            "\n\
             wrone-ui --features gui requires the GTK4/libadwaita development headers.\n\
             Missing: pkg-config, gtk4 or libadwaita-1.\n\
             Ubuntu: sudo apt install pkg-config libgtk-4-dev libadwaita-1-dev\n\
             Then rebuild, or keep the default workspace build (no GTK link).\n"
        );
    }

    println!(
        "cargo:warning=GTK4/libadwaita headers detected; the W-016 settings page is \
         still a reserved headless stub (GUI acceptance is tracked as NOT_RUN)"
    );
}

fn headers_available() -> bool {
    if Command::new("pkg-config")
        .args(["--exists", "gtk4", "libadwaita-1"])
        .status()
        .is_ok_and(|status| status.success())
    {
        return true;
    }

    let gtk = include_candidates("GTK4_INCLUDE_DIR", "/usr/include", "gtk-4.0")
        .into_iter()
        .any(|dir| dir.join("gtk/gtk.h").is_file());
    let adwaita = include_candidates("LIBADWAITA_INCLUDE_DIR", "/usr/include", "libadwaita-1")
        .into_iter()
        .any(|dir| dir.join("adwaita.h").is_file());
    gtk && adwaita
}

fn include_candidates(env_key: &str, prefix: &str, name: &str) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(value) = std::env::var_os(env_key) {
        candidates.push(PathBuf::from(value));
    }
    candidates.push(Path::new(prefix).join(name));
    candidates.push(Path::new("/usr/local/include").join(name));
    candidates
}
