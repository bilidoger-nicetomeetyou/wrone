//! Continuous-dictation app allowlist (ADR-020/ADR-021).
//!
//! The IBus engine receives the client description in
//! `FocusInId(input_context_path, client)`. IBus 1.5.34 documents the value as
//! `gtk4-im:<program>`, `gtk3-im:<program>`, `gnome-shell`, `Qt`,
//! `QIBusInputContext`, `xim` or `fake`.
//!
//! GNOME Wayland reports `gnome-shell` for GTK programs unless
//! `GTK_IM_MODULE=ibus` is set, so the engine also consumes the foreground
//! application name published by the AT-SPI watcher. Matching is deliberately
//! conservative: every identity compares exactly after lower-casing, with
//! `.bin`/`.desktop` stems added as candidates. There is no fuzzy or substring
//! matching. Terminal identities additionally cover dot-separated variants
//! such as Flatpak `.Devel` IDs, but only at a dot boundary.

/// Client names that must never start continuous dictation, even if a user
/// adds them to `ime.continuous_apps`. Terminals are excluded by product
/// requirement, not by a user-configurable switch.
pub const TERMINAL_APPS: &[&str] = &[
    "ptyxis",
    "gnome-terminal",
    "gnome-terminal-server",
    "org.gnome.Ptyxis",
    "org.gnome.Terminal",
    "kgx",
    "gnome-console",
    "org.gnome.Console",
    "xterm",
    "uxterm",
    "rxvt",
    "urxvt",
    "kitty",
    "alacritty",
    "wezterm",
    "konsole",
    "tilix",
    "terminator",
    "foot",
    "st",
    "tabby",
    "warp",
    "blackbox",
    "com.raggesilver.BlackBox",
    "ghostty",
    "com.mitchellh.ghostty",
    "org.wezfurlong.wezterm",
    "io.elementary.terminal",
    "com.github.amezin.ddterm",
];

/// Default allowlist: GNOME Text Editor, LibreOffice Writer and Thunderbird.
///
/// Native program names, Flatpak IDs and the LibreOffice binary are listed
/// because IBus may report any of them depending on the packaging and on
/// whether the client name or the resolved process identity was available.
pub const DEFAULT_CONTINUOUS_APPS: &[&str] = &[
    "gnome-text-editor",
    "org.gnome.TextEditor",
    "soffice",
    "soffice.bin",
    "libreoffice-writer",
    "org.libreoffice.LibreOffice",
    "thunderbird",
    "org.mozilla.Thunderbird",
];

pub fn default_continuous_apps() -> Vec<String> {
    DEFAULT_CONTINUOUS_APPS
        .iter()
        .map(|app| (*app).to_string())
        .collect()
}

/// True when any identity names a terminal. Checked before the allowlist so a
/// terminal can never be enabled from configuration.
pub fn is_terminal_client(client: &str) -> bool {
    is_terminal_identity(client)
}

pub fn is_terminal_identity(value: &str) -> bool {
    app_candidates(value).iter().any(|candidate| {
        TERMINAL_APPS
            .iter()
            .any(|app| same_terminal_family(candidate, app))
    })
}

/// Terminal identities also cover dot-separated variants such as Flatpak
/// `.Devel`/`.Legacy` IDs. Exact suffix matching only: `st` matches
/// `st.something` but never `steam`.
fn same_terminal_family(candidate: &str, terminal: &str) -> bool {
    let candidate = normalize(candidate);
    let terminal = normalize(terminal);
    candidate == terminal
        || candidate
            .strip_prefix(&terminal)
            .is_some_and(|rest| rest.starts_with('.'))
}

/// True when the focused target matches one configured allowlist entry.
///
/// `client` is the raw `FocusInId` description; `app_ids` are identities
/// resolved from the signal sender (`exe` basename, Flatpak app ID). An empty
/// allowlist denies every app. A target with no usable identity (only
/// `gnome-shell`, `Qt`, `xim`, ...) fails closed.
pub fn app_allowed(client: Option<&str>, app_ids: &[String], allowlist: &[String]) -> bool {
    if allowlist.is_empty() {
        return false;
    }
    if identity_candidates(client, app_ids)
        .iter()
        .any(|candidate| is_terminal_identity(candidate))
    {
        return false;
    }
    let mut candidates = Vec::new();
    if let Some(client) = client {
        candidates.extend(app_candidates(client));
    }
    for identity in app_ids {
        candidates.extend(app_candidates(identity));
    }
    candidates.retain(|candidate| !is_unnamed_client(candidate));
    candidates.sort();
    candidates.dedup();
    if candidates.is_empty() {
        return false;
    }
    candidates.iter().any(|candidate| {
        allowlist
            .iter()
            .filter(|app| !is_terminal_identity(app))
            .any(|app| same_app(candidate, app))
    })
}

fn identity_candidates(client: Option<&str>, app_ids: &[String]) -> Vec<String> {
    let mut candidates = Vec::new();
    if let Some(client) = client {
        candidates.push(client.to_string());
    }
    candidates.extend(app_ids.iter().cloned());
    candidates
}

/// Return the app identifiers a user can add to the allowlist.
pub fn app_candidates(client: &str) -> Vec<String> {
    let mut candidates = Vec::new();
    push_candidate(&mut candidates, client);
    if let Some((_, rest)) = client.split_once(':') {
        push_candidate(&mut candidates, rest);
    }
    let mut index = 0;
    while index < candidates.len() {
        let candidate = candidates[index].clone();
        if let Some((_, basename)) = candidate.rsplit_once('/') {
            push_candidate(&mut candidates, basename);
        }
        if let Some(stem) = candidate.strip_suffix(".bin") {
            push_candidate(&mut candidates, stem);
        }
        if let Some(stem) = candidate.strip_suffix(".desktop") {
            push_candidate(&mut candidates, stem);
        }
        index += 1;
    }
    candidates.sort();
    candidates.dedup();
    candidates
}

fn push_candidate(candidates: &mut Vec<String>, value: &str) {
    let normalized = normalize(value);
    if !normalized.is_empty() && !candidates.contains(&normalized) {
        candidates.push(normalized);
    }
}

fn is_unnamed_client(candidate: &str) -> bool {
    matches!(
        candidate,
        "gnome-shell"
            | "qt"
            | "qibusinputcontext"
            | "xim"
            | "fake"
            | "gtk-im"
            | "gtk3-im"
            | "gtk4-im"
    )
}

fn same_app(left: &str, right: &str) -> bool {
    normalize(left) == normalize(right)
}

fn normalize(value: &str) -> String {
    value.trim().trim_start_matches('/').to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allow(apps: &[&str]) -> Vec<String> {
        apps.iter().map(|app| (*app).to_string()).collect()
    }

    #[test]
    fn matches_named_gtk_clients() {
        let apps = allow(&["gnome-text-editor", "thunderbird", "soffice"]);
        assert!(app_allowed(Some("gtk4-im:gnome-text-editor"), &[], &apps));
        assert!(app_allowed(Some("gtk3-im:thunderbird"), &[], &apps));
        assert!(app_allowed(Some("gtk3-im:soffice"), &[], &apps));
        assert!(app_allowed(Some("gtk3-im:soffice.bin"), &[], &apps));
        assert!(app_allowed(
            Some("/usr/lib/libreoffice/program/soffice.bin"),
            &[],
            &apps
        ));
        assert!(!app_allowed(Some("gtk3-im:firefox"), &[], &apps));
    }

    #[test]
    fn matches_external_app_identities_for_gnome_shell_clients() {
        let apps = allow(&["gnome-text-editor", "org.gnome.TextEditor"]);
        assert!(app_allowed(
            Some("gnome-shell"),
            &["/usr/bin/gnome-text-editor".to_string()],
            &apps
        ));
        assert!(app_allowed(
            Some("gnome-shell"),
            &["org.gnome.TextEditor".to_string()],
            &apps
        ));
        assert!(!app_allowed(
            Some("gnome-shell"),
            &["/usr/bin/firefox".to_string()],
            &apps
        ));
    }

    #[test]
    fn matches_flatpak_ids_case_insensitively() {
        let apps = allow(&["org.gnome.TextEditor", "org.mozilla.Thunderbird"]);
        assert!(app_allowed(
            Some("gtk4-im:org.gnome.texteditor"),
            &[],
            &apps
        ));
        assert!(app_allowed(
            Some("gtk3-im:org.mozilla.thunderbird"),
            &[],
            &apps
        ));
    }

    #[test]
    fn unnamed_clients_fail_closed() {
        let apps = allow(&["gnome-shell", "Qt", "QIBusInputContext", "xim", "fake"]);
        for client in ["gnome-shell", "Qt", "QIBusInputContext", "xim", "fake"] {
            assert!(!app_allowed(Some(client), &[], &apps), "{client}");
        }
        assert!(!app_allowed(None, &[], &apps));
    }

    #[test]
    fn terminals_are_never_allowed() {
        let apps = allow(&["ptyxis", "gnome-terminal", "org.gnome.Ptyxis"]);
        assert!(is_terminal_client("gtk4-im:ptyxis"));
        assert!(is_terminal_client("gtk4-im:org.gnome.Ptyxis"));
        assert!(is_terminal_client("/usr/bin/kgx"));
        assert!(!app_allowed(Some("gtk4-im:ptyxis"), &[], &apps));
        assert!(!app_allowed(Some("gtk4-im:org.gnome.Ptyxis"), &[], &apps));
        assert!(!app_allowed(
            Some("gnome-shell"),
            &["org.gnome.Ptyxis".to_string()],
            &apps
        ));
    }

    #[test]
    fn terminal_families_cover_flatpak_and_binary_aliases() {
        for terminal in [
            "org.gnome.Ptyxis.Devel",
            "com.raggesilver.BlackBox.Devel",
            "org.gnome.Terminal.Legacy",
            "/usr/bin/ghostty",
            "org.wezfurlong.wezterm",
            "io.elementary.terminal",
            "com.github.amezin.ddterm",
        ] {
            assert!(is_terminal_client(terminal), "{terminal}");
        }
        assert!(!is_terminal_client("steam"));
        assert!(!is_terminal_client("org.gnome.TextEditor"));
    }

    #[test]
    fn empty_allowlist_denies_everything() {
        assert!(!app_allowed(Some("gtk4-im:gnome-text-editor"), &[], &[]));
    }
}
