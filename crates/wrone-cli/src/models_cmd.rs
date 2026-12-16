//! `wrone models` subcommand (W-016).
//!
//! The manifest is the source of truth for model identity, licenses and
//! checksums. Import verifies every file before creating a symlink, so the
//! data directory never points at an unverified tree and large model files
//! are never copied (F-05).

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use clap::Subcommand;
use wrone_foundation::bundle::{self, BUNDLE_LICENSE};
use wrone_foundation::i18n::{gettext, gettext_args};
use wrone_foundation::models::{ModelKind, ModelManifest, ModelProfile};
use wrone_foundation::paths::WronePaths;

#[derive(Debug, Subcommand)]
pub enum ModelsAction {
    /// Show every manifest profile, its license and its local state.
    List {
        /// Model manifest (defaults to WRONE_MODELS_MANIFEST, the data
        /// directory, then framework/models.toml).
        #[arg(long)]
        manifest: Option<PathBuf>,
        /// Hash every imported file (slow for multi-GB models).
        #[arg(long)]
        verify: bool,
    },
    /// Download a profile from HTTPS (ModelScope first choice) into models.
    Download {
        /// Manifest profile id.
        profile: String,
        #[arg(long)]
        manifest: Option<PathBuf>,
        /// Override the manifest `download_base_url` (mirror or fixture).
        #[arg(long)]
        base_url: Option<String>,
    },
    /// Create, verify or import a self-contained offline model bundle.
    Bundle {
        #[command(subcommand)]
        action: BundleAction,
    },
    /// Symlink an existing model directory after verifying every SHA-256.
    Import {
        /// Manifest profile id.
        profile: String,
        /// Existing directory that contains the manifest files.
        source: PathBuf,
        #[arg(long)]
        manifest: Option<PathBuf>,
        /// Replace an existing symlink that points at another directory.
        #[arg(long)]
        force: bool,
    },
    /// Verify imported models against the manifest (size + SHA-256).
    Verify {
        /// Profile id; omit to verify every imported profile.
        profile: Option<String>,
        #[arg(long)]
        manifest: Option<PathBuf>,
    },
}

#[derive(Debug, Subcommand)]
pub enum BundleAction {
    /// Copy a verified model directory into a self-contained bundle.
    Create {
        /// Manifest profile id.
        profile: String,
        /// Source directory (defaults to the installed models directory).
        #[arg(long)]
        source: Option<PathBuf>,
        /// New bundle directory; must not exist.
        #[arg(long)]
        output: PathBuf,
        /// Full license text to include (defaults to a license record).
        #[arg(long)]
        license_file: Option<PathBuf>,
        #[arg(long)]
        manifest: Option<PathBuf>,
    },
    /// Verify bundle schema, paths, sizes and SHA-256.
    Verify {
        /// Bundle directory created by `bundle create`.
        bundle: PathBuf,
    },
    /// Verify a bundle, then link it into the models directory.
    Import {
        /// Bundle directory created by `bundle create`.
        bundle: PathBuf,
        /// Replace an existing symlink that points at another directory.
        #[arg(long)]
        force: bool,
    },
}

pub fn run(action: ModelsAction) -> Result<()> {
    match action {
        ModelsAction::List { manifest, verify } => list(manifest, verify),
        ModelsAction::Download {
            profile,
            manifest,
            base_url,
        } => download(&profile, manifest, base_url.as_deref()),
        ModelsAction::Bundle { action } => match action {
            BundleAction::Create {
                profile,
                source,
                output,
                license_file,
                manifest,
            } => bundle_create(profile, source, output, license_file, manifest),
            BundleAction::Verify { bundle: path } => bundle_verify(&path),
            BundleAction::Import {
                bundle: path,
                force,
            } => bundle_import(&path, force),
        },
        ModelsAction::Import {
            profile,
            source,
            manifest,
            force,
        } => import(&profile, &source, manifest, force),
        ModelsAction::Verify { profile, manifest } => verify(profile.as_deref(), manifest),
    }
}

pub(crate) fn manifest_path(explicit: Option<PathBuf>) -> Result<PathBuf> {
    if let Some(path) = explicit {
        let display = path.display().to_string();
        anyhow::ensure!(
            path.is_file(),
            "{}",
            gettext_args("model manifest not found: {path}", &[("path", &display)])
        );
        return Ok(path);
    }
    if let Some(value) = std::env::var_os("WRONE_MODELS_MANIFEST") {
        let path = PathBuf::from(value);
        let display = path.display().to_string();
        anyhow::ensure!(
            path.is_file(),
            "{}",
            gettext_args(
                "WRONE_MODELS_MANIFEST={path} is not a file",
                &[("path", &display)]
            )
        );
        return Ok(path);
    }

    let mut candidates = Vec::new();
    if let Ok(paths) = WronePaths::discover() {
        candidates.push(paths.data_dir.join("models.toml"));
    }
    if let Ok(executable) = std::env::current_exe()
        && let Some(bin_dir) = executable.parent()
    {
        candidates.push(bin_dir.join("../share/wrone/models.toml"));
    }
    candidates.push(PathBuf::from("framework/models.toml"));

    for candidate in &candidates {
        if candidate.is_file() {
            return Ok(candidate.clone());
        }
    }
    let looked_at = candidates
        .iter()
        .map(|path| path.display().to_string())
        .collect::<Vec<_>>()
        .join(", ");
    anyhow::bail!(
        "{}",
        gettext_args(
            "model manifest not found (looked at {looked_at}); pass --manifest or set WRONE_MODELS_MANIFEST",
            &[("looked_at", &looked_at)]
        )
    )
}

pub(crate) fn models_root() -> Result<PathBuf> {
    if let Some(value) = std::env::var_os("WRONE_MODELS_DIR") {
        return Ok(PathBuf::from(value));
    }
    Ok(WronePaths::discover()?.models_dir())
}

fn load_manifest(explicit: Option<PathBuf>) -> Result<ModelManifest> {
    let path = manifest_path(explicit)?;
    ModelManifest::load(&path).with_context(|| {
        gettext_args(
            "cannot load model manifest {path}",
            &[("path", &path.display().to_string())],
        )
    })
}

fn list(explicit: Option<PathBuf>, deep: bool) -> Result<()> {
    let manifest = load_manifest(explicit)?;
    let root = models_root()?;
    println!(
        "{}",
        gettext_args(
            "manifest: {count} profiles",
            &[("count", &manifest.profiles.len().to_string())]
        )
    );
    println!(
        "{}",
        gettext_args("models:   {root}", &[("root", &root.display().to_string())])
    );

    for profile in &manifest.profiles {
        let path = root.join(&profile.id);
        let inspection = inspect_profile(profile, &path, deep)?;
        let total_size: u64 = profile.files.iter().map(|file| file.size).sum();
        println!();
        println!("{}  [{}]", profile.id, profile.kind.as_str());
        println!(
            "{}",
            gettext_args("  license: {license}", &[("license", &profile.license)])
        );
        println!(
            "{}",
            gettext_args("  runtime: {runtime}", &[("runtime", &profile.runtime)])
        );
        println!(
            "{}",
            gettext_args(
                "  files:   {count}, {size}",
                &[
                    ("count", &profile.files.len().to_string()),
                    ("size", &format_size(total_size)),
                ]
            )
        );
        println!(
            "{}",
            gettext_args(
                "  path:    {path}",
                &[("path", &path.display().to_string())]
            )
        );
        if let Some(source) = &inspection.linked_from {
            println!(
                "{}",
                gettext_args(
                    "  link:    {link}",
                    &[("link", &source.display().to_string())]
                )
            );
        }
        println!(
            "{}",
            gettext_args("  state:   {state}", &[("state", &inspection.summary())])
        );
        if deep {
            println!(
                "{}",
                gettext_args(
                    "  sha256:  {checksum}",
                    &[("checksum", &inspection.checksum_summary())]
                )
            );
        }
    }
    Ok(())
}

fn verify(profile_id: Option<&str>, explicit: Option<PathBuf>) -> Result<()> {
    let manifest = load_manifest(explicit)?;
    let root = models_root()?;
    let profiles: Vec<&ModelProfile> = match profile_id {
        Some(id) => vec![manifest.find(id).ok_or_else(|| {
            let id = format!("{id:?}");
            anyhow::anyhow!(
                "{}",
                gettext_args(
                    "unknown model profile {id}; run `wrone models list`",
                    &[("id", &id)]
                )
            )
        })?],
        None => manifest.profiles.iter().collect(),
    };

    let mut failed = 0;
    for profile in profiles {
        let path = root.join(&profile.id);
        let inspection = inspect_profile(profile, &path, true)?;
        if inspection.is_ok() {
            println!(
                "{}",
                gettext_args(
                    "PASS {profile} ({files} files, {size})",
                    &[
                        ("profile", &profile.id),
                        ("files", &profile.files.len().to_string()),
                        (
                            "size",
                            &format_size(profile.files.iter().map(|file| file.size).sum())
                        ),
                    ]
                )
            );
        } else {
            failed += 1;
            println!(
                "{}",
                gettext_args(
                    "FAIL {profile} ({path})",
                    &[
                        ("profile", &profile.id),
                        ("path", &path.display().to_string()),
                    ]
                )
            );
            if !inspection.dir_exists {
                println!("  - {}", gettext("directory is missing"));
            }
            for issue in &inspection.issues {
                println!("  - {issue}");
            }
        }
    }
    anyhow::ensure!(
        failed == 0,
        "{}",
        gettext_args(
            "{failed} model profile(s) failed verification",
            &[("failed", &failed.to_string())]
        )
    );
    Ok(())
}

fn import(profile_id: &str, source: &Path, explicit: Option<PathBuf>, force: bool) -> Result<()> {
    let manifest = load_manifest(explicit)?;
    let profile = manifest.find(profile_id).ok_or_else(|| {
        let id = format!("{profile_id:?}");
        anyhow::anyhow!(
            "{}",
            gettext_args(
                "unknown model profile {id}; run `wrone models list`",
                &[("id", &id)]
            )
        )
    })?;

    let source = fs::canonicalize(source).with_context(|| {
        gettext_args(
            "model source {source} is not accessible",
            &[("source", &source.display().to_string())],
        )
    })?;
    let source_display = source.display().to_string();
    anyhow::ensure!(
        source.is_dir(),
        "{}",
        gettext_args(
            "model source {source} is not a directory",
            &[("source", &source_display)]
        )
    );

    // Verify everything before touching the target: a failed import must not
    // leave a link that points at an unverified tree.
    let inspection = inspect_profile(profile, &source, true)?;
    let issues = inspection
        .issues
        .iter()
        .map(|issue| format!("  - {issue}"))
        .collect::<Vec<_>>()
        .join("\n");
    anyhow::ensure!(
        inspection.is_ok(),
        "{}",
        gettext_args(
            "refusing to import {profile}; nothing was linked:\n{issues}",
            &[("profile", &profile.id), ("issues", &issues)]
        )
    );

    link_verified(profile, &source, force)
}

/// Link an already verified source directory into the models root.
fn link_verified(profile: &ModelProfile, source: &Path, force: bool) -> Result<()> {
    let root = models_root()?;
    fs::create_dir_all(&root).with_context(|| {
        gettext_args(
            "cannot create model directory {root}",
            &[("root", &root.display().to_string())],
        )
    })?;
    let target = root.join(&profile.id);

    match fs::symlink_metadata(&target) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            let existing = fs::canonicalize(&target).unwrap_or_else(|_| target.clone());
            if existing == source {
                println!(
                    "{}",
                    gettext_args(
                        "{profile} is already linked to {source}",
                        &[
                            ("profile", &profile.id),
                            ("source", &source.display().to_string()),
                        ]
                    )
                );
                return Ok(());
            }
            anyhow::ensure!(
                force,
                "{}",
                gettext_args(
                    "{target} already links to {existing}; pass --force to replace the link",
                    &[
                        ("target", &target.display().to_string()),
                        ("existing", &existing.display().to_string()),
                    ]
                )
            );
            fs::remove_file(&target)?;
        }
        Ok(metadata) if metadata.is_dir() => {
            anyhow::bail!(
                "{}",
                gettext_args(
                    "{target} is a real directory; refusing to replace it (move it away or use WRONE_MODELS_DIR)",
                    &[("target", &target.display().to_string())]
                )
            );
        }
        Ok(_) => {
            anyhow::bail!(
                "{}",
                gettext_args(
                    "{target} already exists and is not a symlink; refusing to replace it",
                    &[("target", &target.display().to_string())]
                )
            );
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => {
            return Err(err).with_context(|| {
                gettext_args(
                    "cannot inspect {target}",
                    &[("target", &target.display().to_string())],
                )
            });
        }
    }

    #[cfg(unix)]
    std::os::unix::fs::symlink(source, &target).with_context(|| {
        gettext_args(
            "cannot link {target} -> {source}",
            &[
                ("target", &target.display().to_string()),
                ("source", &source.display().to_string()),
            ],
        )
    })?;
    #[cfg(not(unix))]
    anyhow::bail!(
        "{}",
        gettext("model imports use symlinks and require a Unix target")
    );

    println!(
        "{}",
        gettext_args("imported {profile}", &[("profile", &profile.id)])
    );
    println!(
        "{}",
        gettext_args(
            "  source:  {source}",
            &[("source", &source.display().to_string())]
        )
    );
    println!(
        "{}",
        gettext_args(
            "  target:  {target}",
            &[("target", &target.display().to_string())]
        )
    );
    println!(
        "{}",
        gettext_args("  license: {license}", &[("license", &profile.license)])
    );
    println!(
        "{}",
        gettext_args(
            "  files:   {files} verified, {size}",
            &[
                ("files", &profile.files.len().to_string()),
                (
                    "size",
                    &format_size(profile.files.iter().map(|file| file.size).sum())
                ),
            ]
        )
    );
    if let Some(hint) = config_hint(profile, &target) {
        println!("{}", gettext_args("  config:  {hint}", &[("hint", &hint)]));
    }
    Ok(())
}

fn download(
    profile_id: &str,
    explicit: Option<PathBuf>,
    base_override: Option<&str>,
) -> Result<()> {
    let manifest = load_manifest(explicit)?;
    let profile = manifest.find(profile_id).ok_or_else(|| {
        let id = format!("{profile_id:?}");
        anyhow::anyhow!(
            "{}",
            gettext_args(
                "unknown model profile {id}; run `wrone models list`",
                &[("id", &id)]
            )
        )
    })?;
    anyhow::ensure!(
        !profile.files.is_empty(),
        "{}",
        gettext_args(
            "model profile {profile} has no files to download",
            &[("profile", &profile.id)]
        )
    );
    let base = profile.resolved_download_base(base_override)?;
    let root = models_root()?;
    let target = root.join(&profile.id);

    if fs::symlink_metadata(&target).is_ok() {
        let inspection = inspect_profile(profile, &target, true)?;
        let issues = inspection.issues.join("; ");
        anyhow::ensure!(
            inspection.is_ok(),
            "{}",
            gettext_args(
                "{target} already exists but failed verification ({issues}); move it away before downloading",
                &[
                    ("target", &target.display().to_string()),
                    ("issues", &issues),
                ]
            )
        );
        println!(
            "{}",
            gettext_args(
                "{profile} is already installed and verified at {target}",
                &[
                    ("profile", &profile.id),
                    ("target", &target.display().to_string()),
                ]
            )
        );
        return Ok(());
    }

    let curl = find_command("curl").ok_or_else(|| {
        anyhow::anyhow!(
            "{}",
            gettext(
                "`curl` is required for model downloads; install curl, use a mirror, or use `wrone models bundle import` for offline installs"
            )
        )
    })?;

    let staging = root.join(".downloads").join(&profile.id);
    fs::create_dir_all(&staging).with_context(|| {
        gettext_args(
            "cannot create download staging {staging}",
            &[("staging", &staging.display().to_string())],
        )
    })?;
    ensure_inside(&root, &staging)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&staging, fs::Permissions::from_mode(0o700))?;
    }

    println!(
        "{}",
        gettext_args("downloading {profile}", &[("profile", &profile.id)])
    );
    println!("{}", gettext_args("  source:  {base}", &[("base", &base)]));
    println!(
        "{}",
        gettext_args("  license: {license}", &[("license", &profile.license)])
    );

    for file in &profile.files {
        let url = profile.file_download_url(file, &base)?;
        let dest = staging.join(&file.path);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).with_context(|| {
                gettext_args(
                    "cannot create {path}",
                    &[("path", &parent.display().to_string())],
                )
            })?;
            ensure_inside(&staging, parent)?;
        }
        if fs::symlink_metadata(&dest)
            .map(|metadata| metadata.file_type().is_symlink())
            .unwrap_or(false)
        {
            anyhow::bail!(
                "{}",
                gettext_args(
                    "download target {target} is a symlink; refusing",
                    &[("target", &dest.display().to_string())]
                )
            );
        }

        // A completed byte count with the right hash needs no transfer; a
        // larger/complete-but-wrong file is corrupt and must restart.
        if let Ok(metadata) = fs::metadata(&dest) {
            if metadata.len() == file.size {
                let actual = bundle::sha256_file(&dest)?;
                if actual.eq_ignore_ascii_case(&file.sha256) {
                    println!(
                        "  {}",
                        gettext_args("{path} already complete", &[("path", &file.path)])
                    );
                    continue;
                }
                fs::remove_file(&dest)?;
            } else if metadata.len() > file.size {
                fs::remove_file(&dest)?;
            }
        }

        println!(
            "  {}",
            gettext_args(
                "{path} ({size} bytes)",
                &[("path", &file.path), ("size", &file.size.to_string())]
            )
        );
        let status = curl_command(&curl, &base, &dest, &url)
            .status()
            .with_context(|| {
                gettext_args(
                    "cannot execute {curl}",
                    &[("curl", &curl.display().to_string())],
                )
            })?;
        if !status.success() {
            let status = status.to_string();
            anyhow::bail!(
                "{}",
                gettext_args(
                    "download of {file} failed ({status}); partial data is kept at {staging}; rerun the same command to resume",
                    &[
                        ("file", &file.path),
                        ("status", &status),
                        ("staging", &staging.display().to_string()),
                    ]
                )
            );
        }

        let metadata = fs::metadata(&dest).with_context(|| {
            gettext_args(
                "download did not create {dest}",
                &[("dest", &dest.display().to_string())],
            )
        })?;
        if metadata.len() != file.size {
            cleanup_staging(&staging);
            anyhow::bail!(
                "{}",
                gettext_args(
                    "{file} has size {actual} after download (expected {expected}); staging removed",
                    &[
                        ("file", &file.path),
                        ("actual", &metadata.len().to_string()),
                        ("expected", &file.size.to_string()),
                    ]
                )
            );
        }
        let actual = bundle::sha256_file(&dest)?;
        if !actual.eq_ignore_ascii_case(&file.sha256) {
            cleanup_staging(&staging);
            anyhow::bail!(
                "{}",
                gettext_args(
                    "{file} sha256 is {actual} (expected {expected}); staging removed, nothing installed",
                    &[
                        ("file", &file.path),
                        ("actual", &actual),
                        ("expected", &file.sha256),
                    ]
                )
            );
        }
    }

    let files: Vec<serde_json::Value> = profile
        .files
        .iter()
        .map(|file| {
            serde_json::json!({
                "path": file.path,
                "sha256": file.sha256,
                "size": file.size,
            })
        })
        .collect();
    let record = serde_json::json!({
        "schema": "wrone.model-download.v1",
        "profile": profile.id,
        "license": profile.license,
        "source_url": profile.source_url,
        "download_base_url": base,
        "completed_unix": SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or_default(),
        "files": files,
    });
    let record_path = staging.join("download.json");
    fs::write(&record_path, serde_json::to_vec_pretty(&record)?).with_context(|| {
        gettext_args(
            "cannot write {path}",
            &[("path", &record_path.display().to_string())],
        )
    })?;

    if fs::symlink_metadata(&target).is_ok() {
        anyhow::bail!(
            "{}",
            gettext_args(
                "{target} appeared while downloading; staging kept at {staging}",
                &[
                    ("target", &target.display().to_string()),
                    ("staging", &staging.display().to_string()),
                ]
            )
        );
    }
    fs::rename(&staging, &target).with_context(|| {
        gettext_args(
            "cannot publish downloaded models {staging} -> {target}",
            &[
                ("staging", &staging.display().to_string()),
                ("target", &target.display().to_string()),
            ],
        )
    })?;
    let _ = fs::remove_dir(root.join(".downloads"));

    println!(
        "{}",
        gettext_args(
            "PASS {profile} ({files} files, {size})",
            &[
                ("profile", &profile.id),
                ("files", &profile.files.len().to_string()),
                (
                    "size",
                    &format_size(profile.files.iter().map(|file| file.size).sum())
                ),
            ]
        )
    );
    println!(
        "{}",
        gettext_args("  license: {license}", &[("license", &profile.license)])
    );
    println!("{}", gettext_args("  source:  {base}", &[("base", &base)]));
    println!(
        "{}",
        gettext_args(
            "  path:    {path}",
            &[("path", &target.display().to_string())]
        )
    );
    if let Some(hint) = config_hint(profile, &target) {
        println!("{}", gettext_args("  config:  {hint}", &[("hint", &hint)]));
    }
    Ok(())
}

fn curl_command(curl: &Path, base: &str, dest: &Path, url: &str) -> Command {
    let mut command = Command::new(curl);
    command
        .arg("-q")
        .arg("--fail")
        .arg("--show-error")
        .arg("--progress-bar");
    if base.starts_with("https://") {
        command.args([
            "--location",
            "--max-redirs",
            "5",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--tlsv1.2",
        ]);
    } else {
        // Loopback HTTP is only used by the default fixture tests (ADR-014).
        // Redirects stay disabled so the loopback origin cannot pivot.
        command.args([
            "--max-redirs",
            "0",
            "--proto",
            "=http",
            "--proto-redir",
            "=http",
        ]);
    }
    command.args([
        "--connect-timeout",
        "30",
        "--speed-limit",
        "1024",
        "--speed-time",
        "60",
        "--retry",
        "3",
        "--retry-delay",
        "2",
        "--retry-connrefused",
        "--globoff",
        "--user-agent",
    ]);
    command
        .arg(format!("wrone/{}", env!("CARGO_PKG_VERSION")))
        .arg("--continue-at")
        .arg("-")
        .arg("--output")
        .arg(dest)
        .arg(url);
    command
}

fn ensure_inside(root: &Path, path: &Path) -> Result<()> {
    let root = fs::canonicalize(root)?;
    let path = fs::canonicalize(path)?;
    anyhow::ensure!(
        path.starts_with(&root),
        "{}",
        gettext_args(
            "{path} escapes the download staging directory",
            &[("path", &path.display().to_string())]
        )
    );
    Ok(())
}

fn cleanup_staging(staging: &Path) {
    let _ = fs::remove_dir_all(staging);
}

fn find_command(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(name);
        if let Ok(metadata) = fs::metadata(&candidate)
            && metadata.is_file()
        {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if metadata.permissions().mode() & 0o111 == 0 {
                    continue;
                }
            }
            return Some(candidate);
        }
    }
    None
}

fn bundle_create(
    profile_id: String,
    source: Option<PathBuf>,
    output: PathBuf,
    license_file: Option<PathBuf>,
    explicit: Option<PathBuf>,
) -> Result<()> {
    let manifest = load_manifest(explicit)?;
    let profile = manifest.find(&profile_id).ok_or_else(|| {
        let id = format!("{profile_id:?}");
        anyhow::anyhow!(
            "{}",
            gettext_args(
                "unknown model profile {id}; run `wrone models list`",
                &[("id", &id)]
            )
        )
    })?;
    let root = models_root()?;
    let source = source.unwrap_or_else(|| root.join(&profile.id));
    let license_text = match license_file {
        Some(path) => Some(fs::read_to_string(&path).with_context(|| {
            gettext_args(
                "cannot read license file {path}",
                &[("path", &path.display().to_string())],
            )
        })?),
        None => None,
    };

    let inspection = inspect_profile(profile, &source, true)?;
    let issues = inspection
        .issues
        .iter()
        .map(|issue| format!("  - {issue}"))
        .collect::<Vec<_>>()
        .join("\n");
    anyhow::ensure!(
        inspection.is_ok(),
        "{}",
        gettext_args(
            "refusing to bundle {profile}; source failed verification:\n{issues}",
            &[("profile", &profile.id), ("issues", &issues)]
        )
    );

    bundle::create_bundle(profile, &source, &output, license_text.as_deref())?;
    println!(
        "{}",
        gettext_args(
            "bundle created: {output}",
            &[("output", &output.display().to_string())]
        )
    );
    println!(
        "{}",
        gettext_args("  profile: {profile}", &[("profile", &profile.id)])
    );
    println!(
        "{}",
        gettext_args("  license: {license}", &[("license", &profile.license)])
    );
    println!(
        "{}",
        gettext_args(
            "  files:   {files} copied and verified, {size}",
            &[
                ("files", &profile.files.len().to_string()),
                (
                    "size",
                    &format_size(profile.files.iter().map(|file| file.size).sum())
                ),
            ]
        )
    );
    let rendered = output.display().to_string();
    println!(
        "{}",
        gettext_args(
            "  verify:  wrone models bundle verify {output}",
            &[("output", &rendered)]
        )
    );
    println!(
        "{}",
        gettext_args(
            "  import:  wrone models bundle import {output}",
            &[("output", &rendered)]
        )
    );
    println!(
        "{}",
        gettext_args(
            "  note:    {license} records the license; retain the bundle",
            &[("license", BUNDLE_LICENSE)]
        )
    );
    Ok(())
}

fn bundle_verify(path: &Path) -> Result<()> {
    let report = bundle::verify_bundle(path)?;
    println!(
        "{}",
        gettext_args(
            "PASS {profile} ({files} files, {size})",
            &[
                ("profile", &report.profile_id),
                ("files", &report.files.to_string()),
                ("size", &format_size(report.size)),
            ]
        )
    );
    println!(
        "{}",
        gettext_args("  license: {license}", &[("license", &report.license)])
    );
    println!(
        "{}",
        gettext_args(
            "  files:   {path}",
            &[("path", &report.files_dir.display().to_string())]
        )
    );
    Ok(())
}

fn bundle_import(path: &Path, force: bool) -> Result<()> {
    let report = bundle::verify_bundle(path)?;
    println!(
        "{}",
        gettext_args(
            "PASS {profile} bundle ({files} files, {size})",
            &[
                ("profile", &report.profile_id),
                ("files", &report.files.to_string()),
                ("size", &format_size(report.size)),
            ]
        )
    );
    println!(
        "{}",
        gettext_args("  license: {license}", &[("license", &report.license)])
    );
    let source = fs::canonicalize(&report.files_dir).with_context(|| {
        gettext_args(
            "cannot access bundle files directory {path}",
            &[("path", &report.files_dir.display().to_string())],
        )
    })?;
    link_verified(&report.profile, &source, force)
}

fn config_hint(profile: &ModelProfile, target: &Path) -> Option<String> {
    let quoted = shell_quote(target);
    match profile.kind {
        ModelKind::Asr if profile.id.contains("sensevoice") => Some(gettext_args(
            "second pass uses WRONE_ASR_FINAL_DIR={quoted}",
            &[("quoted", &quoted)],
        )),
        ModelKind::Asr => Some(gettext_args(
            "wrone config set asr.model_dir {quoted}",
            &[("quoted", &quoted)],
        )),
        ModelKind::Tts if profile.id.starts_with("tts-qwen3") => Some(gettext_args(
            "HQ TTS (llama.cpp) takes --hq-model/--hq-mmproj; talker dir {quoted}",
            &[("quoted", &quoted)],
        )),
        ModelKind::Tts => Some(gettext_args(
            "wrone config set tts.model_dir {quoted}",
            &[("quoted", &quoted)],
        )),
        ModelKind::Llm => profile.files.first().map(|file| {
            gettext_args(
                "wrone config set llm.model {quoted}",
                &[("quoted", &shell_quote(&target.join(&file.path)))],
            )
        }),
        ModelKind::Vad => None,
    }
}

fn shell_quote(path: &Path) -> String {
    let text = path.display().to_string();
    if text
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || "/._-+".contains(ch))
    {
        text
    } else {
        format!("'{}'", text.replace('\'', "'\\''"))
    }
}

#[derive(Debug, Default)]
pub(crate) struct ProfileInspection {
    pub(crate) dir_exists: bool,
    linked_from: Option<PathBuf>,
    pub(crate) issues: Vec<String>,
    deep: bool,
}

impl ProfileInspection {
    pub(crate) fn is_ok(&self) -> bool {
        self.dir_exists && self.issues.is_empty()
    }

    pub(crate) fn summary(&self) -> String {
        if !self.dir_exists {
            return gettext(
                "missing (run `wrone models download <profile>`, `import`, or `bundle import`)",
            );
        }
        if self.issues.is_empty() {
            if self.deep {
                gettext("imported, sha256 verified")
            } else {
                gettext("imported, sizes match")
            }
        } else {
            gettext_args(
                "invalid ({issues} issue(s))",
                &[("issues", &self.issues.len().to_string())],
            )
        }
    }

    fn checksum_summary(&self) -> String {
        if !self.dir_exists {
            gettext("not checked (missing)")
        } else if self.issues.is_empty() {
            gettext("verified")
        } else {
            gettext_args(
                "failed ({issues} issue(s))",
                &[("issues", &self.issues.len().to_string())],
            )
        }
    }
}

pub(crate) fn inspect_profile(
    profile: &ModelProfile,
    root: &Path,
    deep: bool,
) -> Result<ProfileInspection> {
    let mut inspection = ProfileInspection {
        deep,
        ..ProfileInspection::default()
    };

    match fs::symlink_metadata(root) {
        Ok(metadata) => {
            inspection.dir_exists = root.is_dir();
            if metadata.file_type().is_symlink() {
                inspection.linked_from = fs::read_link(root).ok();
            }
            if !inspection.dir_exists {
                inspection.issues.push(gettext_args(
                    "{path} is not a directory",
                    &[("path", &root.display().to_string())],
                ));
                return Ok(inspection);
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(inspection),
        Err(err) => {
            return Err(err).with_context(|| {
                gettext_args(
                    "cannot inspect {path}",
                    &[("path", &root.display().to_string())],
                )
            });
        }
    }

    for file in &profile.files {
        let path = root.join(&file.path);
        let metadata = match fs::metadata(&path) {
            Ok(metadata) => metadata,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                inspection
                    .issues
                    .push(gettext_args("missing {path}", &[("path", &file.path)]));
                continue;
            }
            Err(err) => {
                let err = err.to_string();
                inspection.issues.push(gettext_args(
                    "cannot stat {path}: {err}",
                    &[("path", &file.path), ("err", &err)],
                ));
                continue;
            }
        };
        if !metadata.is_file() {
            inspection.issues.push(gettext_args(
                "{path} is not a file",
                &[("path", &file.path)],
            ));
            continue;
        }
        if metadata.len() != file.size {
            inspection.issues.push(gettext_args(
                "{path} has size {actual} (expected {expected})",
                &[
                    ("path", &file.path),
                    ("actual", &metadata.len().to_string()),
                    ("expected", &file.size.to_string()),
                ],
            ));
            continue;
        }
        if deep {
            let actual = sha256_file(&path)?;
            if !actual.eq_ignore_ascii_case(&file.sha256) {
                inspection.issues.push(gettext_args(
                    "{path} sha256 is {actual} (expected {expected})",
                    &[
                        ("path", &file.path),
                        ("actual", &actual),
                        ("expected", &file.sha256),
                    ],
                ));
            }
        }
    }
    Ok(inspection)
}

fn sha256_file(path: &Path) -> Result<String> {
    use sha2::{Digest, Sha256};

    let mut file = File::open(path).with_context(|| {
        gettext_args(
            "cannot open {path}",
            &[("path", &path.display().to_string())],
        )
    })?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1024 * 1024];
    loop {
        let read = file.read(&mut buffer).with_context(|| {
            gettext_args(
                "cannot read {path}",
                &[("path", &path.display().to_string())],
            )
        })?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn format_size(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    let value = bytes as f64;
    if value >= GIB {
        format!("{:.2} GiB", value / GIB)
    } else if value >= MIB {
        format!("{:.1} MiB", value / MIB)
    } else if value >= KIB {
        format!("{:.1} KiB", value / KIB)
    } else {
        format!("{bytes} B")
    }
}
