//! Offline gettext-compatible localization for Wrone.
//!
//! English is the source language (the msgid itself). Catalogs live in
//! `po/*.po`, are compiled to `.mo` by `build.rs` and embedded in the shared
//! foundation crate so the CLI, tray and settings window all translate without
//! external tools. At runtime a `.mo` installed under
//! `<locale_root>/<language>/LC_MESSAGES/wrone.mo` overrides the embedded
//! catalog (system `/usr/share/locale` or user
//! `$XDG_DATA_HOME/wrone/locale`). An invalid external file is ignored and
//! never prevents startup.

mod mo;

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use mo::Catalog;

include!(concat!(env!("OUT_DIR"), "/embedded_catalogs.rs"));

/// Upper bound for external `.mo` files; catalog files are a few KiB and a
/// corrupt or hostile file must not make every process allocate arbitrarily.
const MAX_EXTERNAL_MO_BYTES: u64 = 16 * 1024 * 1024;

/// Translate a message id using the process locale.
///
/// The catalog is resolved once from `WRONE_LOCALE`/`LANGUAGE`/`LC_ALL`/
/// `LC_MESSAGES`/`LANG` (gettext precedence), an installed `.mo` override and
/// the embedded catalog compiled from `po/`. Unknown ids and unsupported
/// locales return the English msgid unchanged.
pub fn gettext(msgid: &str) -> String {
    let catalog = process_catalog();
    catalog.lookup(msgid).unwrap_or_else(|| msgid.to_string())
}

/// Translate a msgid containing `{name}` placeholders and substitute each
/// argument. Translators can reorder placeholders without touching Rust code.
pub fn gettext_args(msgid: &str, args: &[(&str, &str)]) -> String {
    let mut text = gettext(msgid);
    for (key, value) in args {
        text = text.replace(&format!("{{{key}}}"), value);
    }
    text
}

/// Translate using the embedded catalogs only. Deterministic for tests and
/// useful when an external override must be ignored.
pub fn translate_embedded(locale: &str, msgid: &str) -> String {
    let Some(tag) = normalize_locale(locale) else {
        return msgid.to_string();
    };
    embedded_lookup(&tag, msgid).unwrap_or_else(|| msgid.to_string())
}

/// Translate `msgid` for an explicit locale, allowing installed `.mo`
/// overrides under the standard directories. The process locale is cached
/// separately; this helper is intended for tests and diagnostics.
pub fn translate_for_locale(locale: &str, msgid: &str) -> String {
    let Some(tag) = normalize_locale(locale) else {
        return msgid.to_string();
    };
    let dirs = process_locale_dirs();
    effective_lookup(&tag, msgid, &dirs).unwrap_or_else(|| msgid.to_string())
}

/// Translate `msgid` for an explicit locale using an external locale root
/// (`<root>/<language>/LC_MESSAGES/wrone.mo`) plus the embedded catalog.
pub fn translate_with_locale_root(locale: &str, msgid: &str, locale_root: &Path) -> String {
    let Some(tag) = normalize_locale(locale) else {
        return msgid.to_string();
    };
    let dirs = [locale_root.to_path_buf()];
    effective_lookup(&tag, msgid, &dirs).unwrap_or_else(|| msgid.to_string())
}

/// Languages compiled into this binary.
pub fn embedded_languages() -> Vec<&'static str> {
    EMBEDDED_CATALOGS.iter().map(|(lang, _)| *lang).collect()
}

/// Resolved process locale tag, if any (`None` means C/POSIX or unset).
pub fn current_locale() -> Option<String> {
    resolve_locale_with(|key| std::env::var(key).ok())
}

/// Normalize a single locale value (`zh_CN.UTF-8`, `zh-TW`, `zh`) to a catalog
/// tag. `C` and `POSIX` resolve to `None` (the source English strings).
pub fn normalize_locale(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let base = trimmed.split(['.', '@']).next().unwrap_or(trimmed);
    if base.is_empty() || base.eq_ignore_ascii_case("C") || base.eq_ignore_ascii_case("POSIX") {
        return None;
    }
    let normalized = base.replace('-', "_");
    let mut parts = normalized.split('_');
    let language = parts.next().unwrap_or("").to_ascii_lowercase();
    if language == "zh" {
        // The first shipped Chinese catalog is Simplified Chinese. Any zh
        // variant falls back to it until separate zh_TW/zh_HK catalogs exist.
        return Some("zh_CN".to_string());
    }
    if language == "en" {
        return Some("en".to_string());
    }
    let region = parts.next().filter(|value| !value.is_empty());
    let tag = match region {
        Some(region) if region.len() == 2 => format!("{language}_{}", region.to_ascii_uppercase()),
        _ => language,
    };
    (!tag.is_empty()).then_some(tag)
}

/// Resolve the GNU gettext locale precedence:
/// `LANGUAGE` (unless the base locale is C/POSIX) overrides
/// `LC_ALL` > `LC_MESSAGES` > `LANG`.
///
/// `WRONE_LOCALE` is a Wrone-specific explicit override handled by
/// [`resolve_locale_from_env`] and the process runtime.
pub fn resolve_locale(
    language: Option<&str>,
    lc_all: Option<&str>,
    lc_messages: Option<&str>,
    lang: Option<&str>,
) -> Option<String> {
    let base_raw = [lc_all, lc_messages, lang]
        .into_iter()
        .flatten()
        .find(|value| !value.trim().is_empty());
    let base = base_raw.and_then(normalize_locale);
    if base_raw.is_some() && base.is_none() {
        // An explicit C/POSIX base locale disables LANGUAGE translations.
        return None;
    }
    if let Some(language) = language.filter(|value| !value.trim().is_empty()) {
        for candidate in language.split(':') {
            if let Some(tag) = normalize_locale(candidate) {
                return Some(tag);
            }
        }
    }
    base
}

/// Resolve a locale from a list of environment pairs. Used by tests and as
/// the single implementation behind the process locale lookup.
pub fn resolve_locale_from_env(env: &[(&str, &str)]) -> Option<String> {
    resolve_locale_with(|key| {
        env.iter()
            .find(|(name, _)| *name == key)
            .map(|(_, value)| (*value).to_string())
    })
}

fn resolve_locale_with(lookup: impl Fn(&str) -> Option<String>) -> Option<String> {
    if let Some(explicit) = lookup("WRONE_LOCALE").filter(|value| !value.trim().is_empty()) {
        return normalize_locale(&explicit);
    }
    resolve_locale(
        lookup("LANGUAGE").as_deref(),
        lookup("LC_ALL").as_deref(),
        lookup("LC_MESSAGES").as_deref(),
        lookup("LANG").as_deref(),
    )
}

/// Compile GNU PO text into GNU MO bytes. Exposed for packaging scripts and
/// the hidden `wrone compile-po` build helper.
pub fn compile_po(po: &str) -> Result<Vec<u8>, String> {
    Ok(Catalog::from_po(po)?.to_mo())
}

/// Compile a `.po` file to a `.mo` file, creating parent directories.
pub fn compile_po_file(input: &Path, output: &Path) -> Result<(), String> {
    let po = std::fs::read_to_string(input)
        .map_err(|err| format!("cannot read {}: {err}", input.display()))?;
    let bytes = compile_po(&po).map_err(|err| format!("{}: {err}", input.display()))?;
    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("cannot create {}: {err}", parent.display()))?;
    }
    std::fs::write(output, bytes).map_err(|err| format!("cannot write {}: {err}", output.display()))
}

struct EffectiveCatalog {
    locale: Option<String>,
    external: Option<Catalog>,
}

impl EffectiveCatalog {
    fn lookup(&self, msgid: &str) -> Option<String> {
        let tag = self.locale.as_deref()?;
        if let Some(external) = &self.external
            && let Some(text) = external.lookup(msgid)
        {
            return Some(text.to_string());
        }
        embedded_lookup(tag, msgid)
    }
}

fn process_catalog() -> &'static EffectiveCatalog {
    static PROCESS: OnceLock<EffectiveCatalog> = OnceLock::new();
    PROCESS.get_or_init(|| {
        let locale = resolve_locale_with(|key| std::env::var(key).ok());
        let dirs = process_locale_dirs();
        let external = locale
            .as_deref()
            .and_then(|tag| load_external_catalog(tag, &dirs));
        EffectiveCatalog { locale, external }
    })
}

fn effective_lookup(tag: &str, msgid: &str, dirs: &[PathBuf]) -> Option<String> {
    if let Some(external) = load_external_catalog(tag, dirs)
        && let Some(text) = external.lookup(msgid)
    {
        return Some(text.to_string());
    }
    embedded_lookup(tag, msgid)
}

fn catalog_candidates(tag: &str) -> Vec<&str> {
    let mut candidates = vec![tag];
    if let Some((language, _)) = tag.split_once('_')
        && !candidates.contains(&language)
    {
        candidates.push(language);
    }
    candidates
}

fn embedded_catalogs() -> &'static Vec<(String, Catalog)> {
    static PARSED: OnceLock<Vec<(String, Catalog)>> = OnceLock::new();
    PARSED.get_or_init(|| {
        EMBEDDED_CATALOGS
            .iter()
            .map(|(lang, bytes)| {
                let catalog = Catalog::from_mo(bytes)
                    .unwrap_or_else(|err| panic!("embedded catalog {lang} is invalid: {err}"));
                ((*lang).to_string(), catalog)
            })
            .collect()
    })
}

fn embedded_lookup(tag: &str, msgid: &str) -> Option<String> {
    for candidate in catalog_candidates(tag) {
        if let Some((_, catalog)) = embedded_catalogs()
            .iter()
            .find(|(lang, _)| lang == candidate)
        {
            if let Some(text) = catalog.lookup(msgid) {
                return Some(text.to_string());
            }
            // A catalog exists for this language but does not contain the
            // msgid: the source English string is the fallback.
            return None;
        }
    }
    None
}

fn load_external_catalog(tag: &str, dirs: &[PathBuf]) -> Option<Catalog> {
    for candidate in catalog_candidates(tag) {
        for root in dirs {
            let path = root.join(candidate).join("LC_MESSAGES").join("wrone.mo");
            let Ok(metadata) = std::fs::metadata(&path) else {
                continue;
            };
            if metadata.len() > MAX_EXTERNAL_MO_BYTES {
                continue;
            }
            let Ok(bytes) = std::fs::read(&path) else {
                continue;
            };
            if let Ok(catalog) = Catalog::from_mo(&bytes)
                && !catalog.is_empty()
            {
                return Some(catalog);
            }
        }
    }
    None
}

fn process_locale_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(value) = std::env::var_os("WRONE_LOCALE_DIR").filter(|value| !value.is_empty()) {
        dirs.push(PathBuf::from(value));
    }
    if let Some(data_home) = non_empty_path_var("XDG_DATA_HOME") {
        dirs.push(data_home.join("wrone/locale"));
        dirs.push(data_home.join("locale"));
    } else if let Some(home) = non_empty_path_var("HOME") {
        dirs.push(home.join(".local/share/wrone/locale"));
        dirs.push(home.join(".local/share/locale"));
    }
    dirs.push(PathBuf::from("/usr/share/locale"));
    dirs
}

fn non_empty_path_var(key: &str) -> Option<PathBuf> {
    std::env::var_os(key)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}
