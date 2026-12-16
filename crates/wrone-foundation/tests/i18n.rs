use std::fs;
use std::path::Path;

use wrone_foundation::i18n::{
    compile_po, resolve_locale, resolve_locale_from_env, translate_embedded,
    translate_with_locale_root,
};

#[test]
fn embedded_catalogs_switch_between_english_and_chinese() {
    assert_eq!(translate_embedded("en", "Save"), "Save");
    assert_eq!(translate_embedded("zh_CN", "Save"), "保存");
    assert_eq!(translate_embedded("zh_CN", "Close"), "关闭");
    // Unknown message ids fall back to the English source string.
    assert_eq!(
        translate_embedded("zh_CN", "untranslated msgid"),
        "untranslated msgid"
    );
    // Unsupported locales fall back to the source string.
    assert_eq!(translate_embedded("fr_FR", "Save"), "Save");
}

#[test]
fn locale_resolution_follows_gettext_precedence_and_normalizes_tags() {
    assert_eq!(
        resolve_locale(Some("zh_CN"), Some("en_US.UTF-8"), Some("C"), Some("POSIX")),
        Some("zh_CN".to_string())
    );
    assert_eq!(
        resolve_locale(
            None,
            Some("zh_CN.UTF-8"),
            Some("en_US.UTF-8"),
            Some("en_US.UTF-8")
        ),
        Some("zh_CN".to_string())
    );
    assert_eq!(
        resolve_locale(None, None, Some("zh_CN.UTF-8"), Some("en_US.UTF-8")),
        Some("zh_CN".to_string())
    );
    assert_eq!(
        resolve_locale(None, None, None, Some("zh_CN.UTF-8")),
        Some("zh_CN".to_string())
    );
    assert_eq!(
        resolve_locale(None, None, None, Some("zh_CN.UTF-8")),
        Some("zh_CN".to_string())
    );
    assert_eq!(
        resolve_locale(None, None, None, Some("zh_CN")),
        Some("zh_CN".to_string())
    );
    assert_eq!(
        resolve_locale(None, None, None, Some("zh")),
        Some("zh_CN".to_string())
    );
    assert_eq!(
        resolve_locale(None, None, None, Some("zh-TW")),
        Some("zh_CN".to_string())
    );
    assert_eq!(
        resolve_locale(None, None, None, Some("en_US.UTF-8")),
        Some("en".to_string())
    );
    assert_eq!(resolve_locale(None, None, None, Some("C")), None);
    assert_eq!(resolve_locale(None, None, None, Some("POSIX")), None);
    assert_eq!(resolve_locale(None, None, None, None), None);

    // LANGUAGE overrides the base locale unless the base locale is C/POSIX.
    assert_eq!(
        resolve_locale_from_env(&[("LANG", "zh_CN.UTF-8"), ("LANGUAGE", "en_US:zh_CN")]),
        Some("en".to_string())
    );
    assert_eq!(
        resolve_locale_from_env(&[("LC_ALL", "C"), ("LANGUAGE", "zh_CN")]),
        None
    );
    assert_eq!(
        resolve_locale_from_env(&[("WRONE_LOCALE", "zh_CN"), ("LC_ALL", "C")]),
        Some("zh_CN".to_string())
    );
}

#[test]
fn compile_po_emits_a_gnu_mo_catalog_used_as_an_external_override() {
    let po = r#"
msgid ""
msgstr ""
"Language: zh_CN\n"

# a comment
msgid "Save"
msgstr "存储"

msgid "Multi line"
msgstr ""
"第一行\n"
"第二行 \"quoted\""
"#;
    let bytes = compile_po(po).expect("valid PO");
    assert!(bytes.starts_with(&[0xde, 0x12, 0x04, 0x95]));

    let root = tempfile::tempdir().unwrap();
    let locale_dir = root.path().join("zh_CN/LC_MESSAGES");
    fs::create_dir_all(&locale_dir).unwrap();
    fs::write(locale_dir.join("wrone.mo"), bytes).unwrap();

    assert_eq!(
        translate_with_locale_root("zh_CN", "Save", root.path()),
        "存储"
    );
    assert_eq!(
        translate_with_locale_root("zh_CN", "Multi line", root.path()),
        "第一行\n第二行 \"quoted\""
    );
    // Missing entries fall back to the embedded catalog, not to raw English.
    assert_eq!(
        translate_with_locale_root("zh_CN", "Close", root.path()),
        "关闭"
    );
    // An invalid external file is ignored instead of crashing.
    fs::write(locale_dir.join("wrone.mo"), b"not a mo file").unwrap();
    assert_eq!(
        translate_with_locale_root("zh_CN", "Save", root.path()),
        "保存"
    );
}

#[test]
fn compile_po_rejects_malformed_entries() {
    assert!(compile_po("msgid \"unterminated\nmsgstr \"x\"").is_err());
    assert!(compile_po("msgstr \"orphan\"\n").is_err());
    assert!(compile_po("msgid \"missing translation\"\n").is_err());
}

#[test]
fn locale_root_without_external_files_uses_embedded_catalogs() {
    let root = tempfile::tempdir().unwrap();
    assert_eq!(
        translate_with_locale_root("zh_CN", "Save", root.path()),
        "保存"
    );
    assert_eq!(
        translate_with_locale_root("en", "Save", root.path()),
        "Save"
    );
    let _ = Path::new(".");
}
