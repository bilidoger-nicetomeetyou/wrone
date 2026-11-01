//! Locate and connect to the IBus private message bus.

use std::path::PathBuf;

use anyhow::{Context, Result};
/// Well-known bus name derived from the component name in
/// `packaging/wrone-ibus.component.xml`.
pub const ENGINE_BUS_NAME: &str = "org.freedesktop.IBus.wrone";

/// Locate the address of the IBus private message bus.
///
/// IBus 1.5.34 runs its own bus and publishes the address in
/// `$XDG_CONFIG_HOME/ibus/bus/<machine-id>-<display>`. `IBUS_ADDRESS` wins when
/// set, matching libibus.
pub fn discover_address() -> Result<String> {
    if let Some(address) = std::env::var_os("IBUS_ADDRESS") {
        let address = address.to_string_lossy().trim().to_string();
        if !address.is_empty() {
            return Ok(address);
        }
    }

    let directory = bus_directory()?;
    let display = current_display_key();
    let mut files = std::fs::read_dir(&directory)
        .with_context(|| format!("cannot read IBus bus directory {}", directory.display()))?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.is_file())
        .collect::<Vec<_>>();
    files.sort_by_key(|path| {
        std::fs::metadata(path)
            .and_then(|meta| meta.modified())
            .ok()
    });
    files.reverse();

    let preferred = display.as_ref().and_then(|display| {
        let suffix = format!("-{display}");
        files.iter().find(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.ends_with(&suffix))
        })
    });
    let path = preferred.or_else(|| files.first()).context(format!(
        "no IBus bus address file in {}; is ibus-daemon running?",
        directory.display()
    ))?;

    let text = std::fs::read_to_string(path)
        .with_context(|| format!("cannot read IBus bus address file {}", path.display()))?;
    parse_address_file(&text).with_context(|| {
        format!(
            "IBus bus address file {} has no IBUS_ADDRESS entry",
            path.display()
        )
    })
}

fn bus_directory() -> Result<PathBuf> {
    if let Some(config) = std::env::var_os("XDG_CONFIG_HOME") {
        return Ok(PathBuf::from(config).join("ibus/bus"));
    }
    let home = std::env::var_os("HOME").context("HOME is not set")?;
    Ok(PathBuf::from(home).join(".config/ibus/bus"))
}

fn current_display_key() -> Option<String> {
    let display = std::env::var("WAYLAND_DISPLAY")
        .ok()
        .filter(|value| !value.is_empty())
        .or_else(|| {
            std::env::var("DISPLAY")
                .ok()
                .filter(|value| !value.is_empty())
        })?;
    let key = display.trim_start_matches(':').replace('/', "_");
    if key.is_empty() { None } else { Some(key) }
}

pub fn parse_address_file(contents: &str) -> Option<String> {
    contents.lines().find_map(|line| {
        line.trim()
            .strip_prefix("IBUS_ADDRESS=")
            .map(str::trim)
            .filter(|address| !address.is_empty())
            .map(ToString::to_string)
    })
}

/// Connect to the IBus private bus. The returned connection is the one the
/// engine must use for name ownership, object export and signal emission.
pub async fn connect() -> Result<zbus::Connection> {
    let address = discover_address()?;
    let connection = zbus::connection::Builder::address(address.as_str())
        .with_context(|| format!("invalid IBus bus address '{address}'"))?
        .build()
        .await
        .with_context(|| format!("cannot connect to the IBus bus at {address}"))?;
    Ok(connection)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_address_file() {
        let text = "# comment\nIBUS_ADDRESS=unix:path=/tmp/ibus-bus,guid=abc\n";
        assert_eq!(
            parse_address_file(text).as_deref(),
            Some("unix:path=/tmp/ibus-bus,guid=abc")
        );
        assert_eq!(parse_address_file("IBUS_ADDRESS=\n"), None);
        assert_eq!(parse_address_file("nothing\n"), None);
    }
}
