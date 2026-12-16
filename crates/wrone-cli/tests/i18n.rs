#![cfg(unix)]

//! End-to-end locale switching for the `wrone` binary.
//!
//! Every test runs the real binary with an isolated environment so the
//! user's locale, config and installed catalogs never leak in.

use std::fs;
use std::process::{Command, Output};

use tempfile::TempDir;

struct Sandbox {
    root: TempDir,
}

impl Sandbox {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        for dir in ["home", "cfg", "data", "cache", "run", "locale"] {
            fs::create_dir_all(root.path().join(dir)).unwrap();
        }
        Self { root }
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_wrone"));
        command
            .env("HOME", self.root.path().join("home"))
            .env("XDG_CONFIG_HOME", self.root.path().join("cfg"))
            .env("XDG_DATA_HOME", self.root.path().join("data"))
            .env("XDG_CACHE_HOME", self.root.path().join("cache"))
            .env("XDG_RUNTIME_DIR", self.root.path().join("run"))
            .env("WRONE_LOCALE_DIR", self.root.path().join("locale"))
            .env_remove("LANGUAGE")
            .env_remove("LC_ALL")
            .env_remove("LC_MESSAGES")
            .env_remove("LANG")
            .env_remove("WRONE_LOCALE")
            .env_remove("WRONE_MODELS_DIR")
            .env_remove("WRONE_MODELS_MANIFEST");
        command
    }

    fn run_with_lang(&self, lang: &str, args: &[&str]) -> Output {
        self.command()
            .env("LANG", lang)
            .args(args)
            .output()
            .unwrap()
    }

    fn root_path(&self) -> &std::path::Path {
        self.root.path()
    }
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn help_and_subcommand_text_switch_with_lang() {
    let sandbox = Sandbox::new();

    let english = sandbox.run_with_lang("en", &["--help"]);
    assert!(english.status.success(), "{}", stderr(&english));
    let english_text = stdout(&english);
    assert!(english_text.contains("Offline voice input for Ubuntu"));
    assert!(english_text.contains("Check runtime dependencies, paths and configuration"));
    assert!(!english_text.contains("适用于 Ubuntu 的离线语音输入"));

    let chinese = sandbox.run_with_lang("zh_CN", &["--help"]);
    assert!(chinese.status.success(), "{}", stderr(&chinese));
    let chinese_text = stdout(&chinese);
    assert!(chinese_text.contains("适用于 Ubuntu 的离线语音输入"));
    assert!(chinese_text.contains("检查运行时依赖、路径和配置"));
    assert!(!chinese_text.contains("Offline voice input for Ubuntu"));

    let config_help = sandbox.run_with_lang("zh_CN", &["config", "--help"]);
    assert!(config_help.status.success(), "{}", stderr(&config_help));
    assert!(stdout(&config_help).contains("按键路径读取或修改配置值"));
    assert!(!stdout(&config_help).contains("Read or modify configuration values"));
}

#[test]
fn locale_precedence_matches_gettext_rules() {
    let sandbox = Sandbox::new();

    // LANGUAGE overrides LANG unless the base locale is C/POSIX.
    let language_wins = sandbox
        .command()
        .env("LANG", "zh_CN.UTF-8")
        .env("LANGUAGE", "en_US")
        .args(["--help"])
        .output()
        .unwrap();
    assert!(stdout(&language_wins).contains("Offline voice input for Ubuntu"));

    let c_disables_language = sandbox
        .command()
        .env("LANG", "C")
        .env("LANGUAGE", "zh_CN")
        .args(["--help"])
        .output()
        .unwrap();
    assert!(stdout(&c_disables_language).contains("Offline voice input for Ubuntu"));

    // WRONE_LOCALE is the explicit Wrone override.
    let explicit = sandbox
        .command()
        .env("LANG", "C")
        .env("WRONE_LOCALE", "zh_CN")
        .args(["--help"])
        .output()
        .unwrap();
    assert!(stdout(&explicit).contains("适用于 Ubuntu 的离线语音输入"));
}

#[test]
fn config_output_and_errors_use_the_selected_locale() {
    let sandbox = Sandbox::new();

    let chinese = sandbox.run_with_lang("zh_CN", &["config", "set", "llm.timeout_ms", "2500"]);
    assert!(chinese.status.success(), "{}", stderr(&chinese));
    assert!(stdout(&chinese).contains("已写入"), "{}", stdout(&chinese));

    let english = sandbox.run_with_lang("en_US", &["config", "set", "llm.timeout_ms", "2600"]);
    assert!(english.status.success(), "{}", stderr(&english));
    assert!(stdout(&english).contains("wrote"), "{}", stdout(&english));

    let invalid = sandbox.run_with_lang("zh_CN", &["completions", "powershell"]);
    assert!(!invalid.status.success());
    let combined = format!("{}{}", stdout(&invalid), stderr(&invalid));
    assert!(
        combined.contains("不支持的 shell \"powershell\"：应为 bash、zsh 或 fish"),
        "{combined}"
    );

    let invalid_en = sandbox.run_with_lang("en", &["completions", "powershell"]);
    assert!(!invalid_en.status.success());
    let combined_en = format!("{}{}", stdout(&invalid_en), stderr(&invalid_en));
    assert!(
        combined_en.contains("unsupported shell")
            && combined_en.contains("expected bash, zsh or fish"),
        "{combined_en}"
    );
}

#[test]
fn installed_mo_override_wins_and_invalid_mo_falls_back_to_embedded() {
    let sandbox = Sandbox::new();
    let po_path = sandbox.root_path().join("custom.po");
    fs::write(
        &po_path,
        "msgid \"\"\nmsgstr \"\"\n\"Language: zh_CN\\n\"\n\n\
         msgid \"Offline voice input for Ubuntu\"\nmsgstr \"自定义本地化覆盖\"\n",
    )
    .unwrap();
    let mo_path = sandbox
        .root_path()
        .join("locale/zh_CN/LC_MESSAGES/wrone.mo");

    let compiled = sandbox
        .command()
        .args([
            "compile-po",
            po_path.to_str().unwrap(),
            mo_path.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(compiled.status.success(), "{}", stderr(&compiled));
    assert!(mo_path.is_file());

    let overridden = sandbox.run_with_lang("zh_CN", &["--help"]);
    assert!(overridden.status.success(), "{}", stderr(&overridden));
    let text = stdout(&overridden);
    assert!(text.contains("自定义本地化覆盖"), "{text}");
    assert!(!text.contains("适用于 Ubuntu 的离线语音输入"), "{text}");
    // Strings missing from the external catalog still come from the embedded one.
    assert!(text.contains("检查运行时依赖、路径和配置"), "{text}");

    fs::write(&mo_path, b"not a GNU mo file").unwrap();
    let fallback = sandbox.run_with_lang("zh_CN", &["--help"]);
    assert!(fallback.status.success(), "{}", stderr(&fallback));
    assert!(stdout(&fallback).contains("适用于 Ubuntu 的离线语音输入"));
}

#[test]
fn compile_po_rejects_a_malformed_catalog() {
    let sandbox = Sandbox::new();
    let po_path = sandbox.root_path().join("broken.po");
    let mo_path = sandbox.root_path().join("broken.mo");
    fs::write(&po_path, "msgid \"unterminated\nmsgstr \"x\"\n").unwrap();
    let output = sandbox
        .command()
        .args([
            "compile-po",
            po_path.to_str().unwrap(),
            mo_path.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(!mo_path.exists());
}
