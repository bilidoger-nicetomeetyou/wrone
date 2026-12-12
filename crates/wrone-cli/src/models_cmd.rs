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
        anyhow::ensure!(
            path.is_file(),
            "model manifest not found: {}",
            path.display()
        );
        return Ok(path);
    }
    if let Some(value) = std::env::var_os("WRONE_MODELS_MANIFEST") {
        let path = PathBuf::from(value);
        anyhow::ensure!(
            path.is_file(),
            "WRONE_MODELS_MANIFEST={} is not a file",
            path.display()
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
        "model manifest not found (looked at {looked_at}); pass --manifest or set WRONE_MODELS_MANIFEST"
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
    ModelManifest::load(&path)
        .with_context(|| format!("cannot load model manifest {}", path.display()))
}

fn list(explicit: Option<PathBuf>, deep: bool) -> Result<()> {
    let manifest = load_manifest(explicit)?;
    let root = models_root()?;
    println!("manifest: {} profiles", manifest.profiles.len());
    println!("models:   {}", root.display());

    for profile in &manifest.profiles {
        let path = root.join(&profile.id);
        let inspection = inspect_profile(profile, &path, deep)?;
        let total_size: u64 = profile.files.iter().map(|file| file.size).sum();
        println!();
        println!("{}  [{}]", profile.id, profile.kind.as_str());
        println!("  license: {}", profile.license);
        println!("  runtime: {}", profile.runtime);
        println!(
            "  files:   {}, {}",
            profile.files.len(),
            format_size(total_size)
        );
        println!("  path:    {}", path.display());
        if let Some(source) = &inspection.linked_from {
            println!("  link:    {}", source.display());
        }
        println!("  state:   {}", inspection.summary());
        if deep {
            println!("  sha256:  {}", inspection.checksum_summary());
        }
    }
    Ok(())
}

fn verify(profile_id: Option<&str>, explicit: Option<PathBuf>) -> Result<()> {
    let manifest = load_manifest(explicit)?;
    let root = models_root()?;
    let profiles: Vec<&ModelProfile> = match profile_id {
        Some(id) => vec![manifest.find(id).ok_or_else(|| {
            anyhow::anyhow!("unknown model profile {id:?}; run `wrone models list`")
        })?],
        None => manifest.profiles.iter().collect(),
    };

    let mut failed = 0;
    for profile in profiles {
        let path = root.join(&profile.id);
        let inspection = inspect_profile(profile, &path, true)?;
        if inspection.is_ok() {
            println!(
                "PASS {} ({} files, {})",
                profile.id,
                profile.files.len(),
                format_size(profile.files.iter().map(|file| file.size).sum())
            );
        } else {
            failed += 1;
            println!("FAIL {} ({})", profile.id, path.display());
            if !inspection.dir_exists {
                println!("  - directory is missing");
            }
            for issue in &inspection.issues {
                println!("  - {issue}");
            }
        }
    }
    anyhow::ensure!(failed == 0, "{failed} model profile(s) failed verification");
    Ok(())
}

fn import(profile_id: &str, source: &Path, explicit: Option<PathBuf>, force: bool) -> Result<()> {
    let manifest = load_manifest(explicit)?;
    let profile = manifest.find(profile_id).ok_or_else(|| {
        anyhow::anyhow!("unknown model profile {profile_id:?}; run `wrone models list`")
    })?;

    let source = fs::canonicalize(source)
        .with_context(|| format!("model source {} is not accessible", source.display()))?;
    anyhow::ensure!(
        source.is_dir(),
        "model source {} is not a directory",
        source.display()
    );

    // Verify everything before touching the target: a failed import must not
    // leave a link that points at an unverified tree.
    let inspection = inspect_profile(profile, &source, true)?;
    anyhow::ensure!(
        inspection.is_ok(),
        "refusing to import {}; nothing was linked:\n{}",
        profile.id,
        inspection
            .issues
            .iter()
            .map(|issue| format!("  - {issue}"))
            .collect::<Vec<_>>()
            .join("\n")
    );

    link_verified(profile, &source, force)
}

/// Link an already verified source directory into the models root.
fn link_verified(profile: &ModelProfile, source: &Path, force: bool) -> Result<()> {
    let root = models_root()?;
    fs::create_dir_all(&root)
        .with_context(|| format!("cannot create model directory {}", root.display()))?;
    let target = root.join(&profile.id);

    match fs::symlink_metadata(&target) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            let existing = fs::canonicalize(&target).unwrap_or_else(|_| target.clone());
            if existing == source {
                println!("{} is already linked to {}", profile.id, source.display());
                return Ok(());
            }
            anyhow::ensure!(
                force,
                "{} already links to {}; pass --force to replace the link",
                target.display(),
                existing.display()
            );
            fs::remove_file(&target)?;
        }
        Ok(metadata) if metadata.is_dir() => {
            anyhow::bail!(
                "{} is a real directory; refusing to replace it (move it away or use WRONE_MODELS_DIR)",
                target.display()
            );
        }
        Ok(_) => {
            anyhow::bail!(
                "{} already exists and is not a symlink; refusing to replace it",
                target.display()
            );
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => {
            return Err(err).with_context(|| format!("cannot inspect {}", target.display()));
        }
    }

    #[cfg(unix)]
    std::os::unix::fs::symlink(source, &target)
        .with_context(|| format!("cannot link {} -> {}", target.display(), source.display()))?;
    #[cfg(not(unix))]
    anyhow::bail!("model imports use symlinks and require a Unix target");

    println!("imported {}", profile.id);
    println!("  source:  {}", source.display());
    println!("  target:  {}", target.display());
    println!("  license: {}", profile.license);
    println!(
        "  files:   {} verified, {}",
        profile.files.len(),
        format_size(profile.files.iter().map(|file| file.size).sum())
    );
    if let Some(hint) = config_hint(profile, &target) {
        println!("  config:  {hint}");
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
        anyhow::anyhow!("unknown model profile {profile_id:?}; run `wrone models list`")
    })?;
    anyhow::ensure!(
        !profile.files.is_empty(),
        "model profile {} has no files to download",
        profile.id
    );
    let base = profile.resolved_download_base(base_override)?;
    let root = models_root()?;
    let target = root.join(&profile.id);

    if fs::symlink_metadata(&target).is_ok() {
        let inspection = inspect_profile(profile, &target, true)?;
        anyhow::ensure!(
            inspection.is_ok(),
            "{} already exists but failed verification ({}); move it away before downloading",
            target.display(),
            inspection
                .issues
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join("; ")
        );
        println!(
            "{} is already installed and verified at {}",
            profile.id,
            target.display()
        );
        return Ok(());
    }

    let curl = find_command("curl").ok_or_else(|| {
        anyhow::anyhow!(
            "`curl` is required for model downloads; install curl, use a mirror, \
             or use `wrone models bundle import` for offline installs"
        )
    })?;

    let staging = root.join(".downloads").join(&profile.id);
    fs::create_dir_all(&staging)
        .with_context(|| format!("cannot create download staging {}", staging.display()))?;
    ensure_inside(&root, &staging)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&staging, fs::Permissions::from_mode(0o700))?;
    }

    println!("downloading {}", profile.id);
    println!("  source:  {base}");
    println!("  license: {}", profile.license);

    for file in &profile.files {
        let url = profile.file_download_url(file, &base)?;
        let dest = staging.join(&file.path);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("cannot create {}", parent.display()))?;
            ensure_inside(&staging, parent)?;
        }
        if fs::symlink_metadata(&dest)
            .map(|metadata| metadata.file_type().is_symlink())
            .unwrap_or(false)
        {
            anyhow::bail!("download target {} is a symlink; refusing", dest.display());
        }

        // A completed byte count with the right hash needs no transfer; a
        // larger/complete-but-wrong file is corrupt and must restart.
        if let Ok(metadata) = fs::metadata(&dest) {
            if metadata.len() == file.size {
                let actual = bundle::sha256_file(&dest)?;
                if actual.eq_ignore_ascii_case(&file.sha256) {
                    println!("  {} already complete", file.path);
                    continue;
                }
                fs::remove_file(&dest)?;
            } else if metadata.len() > file.size {
                fs::remove_file(&dest)?;
            }
        }

        println!("  {} ({} bytes)", file.path, file.size);
        let status = curl_command(&curl, &base, &dest, &url)
            .status()
            .with_context(|| format!("cannot execute {}", curl.display()))?;
        if !status.success() {
            anyhow::bail!(
                "download of {} failed ({status}); partial data is kept at {}; \
                 rerun the same command to resume",
                file.path,
                staging.display()
            );
        }

        let metadata = fs::metadata(&dest)
            .with_context(|| format!("download did not create {}", dest.display()))?;
        if metadata.len() != file.size {
            cleanup_staging(&staging);
            anyhow::bail!(
                "{} has size {} after download (expected {}); staging removed",
                file.path,
                metadata.len(),
                file.size
            );
        }
        let actual = bundle::sha256_file(&dest)?;
        if !actual.eq_ignore_ascii_case(&file.sha256) {
            cleanup_staging(&staging);
            anyhow::bail!(
                "{} sha256 is {actual} (expected {}); staging removed, nothing installed",
                file.path,
                file.sha256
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
    fs::write(&record_path, serde_json::to_vec_pretty(&record)?)
        .with_context(|| format!("cannot write {}", record_path.display()))?;

    if fs::symlink_metadata(&target).is_ok() {
        anyhow::bail!(
            "{} appeared while downloading; staging kept at {}",
            target.display(),
            staging.display()
        );
    }
    fs::rename(&staging, &target).with_context(|| {
        format!(
            "cannot publish downloaded models {} -> {}",
            staging.display(),
            target.display()
        )
    })?;
    let _ = fs::remove_dir(root.join(".downloads"));

    println!(
        "PASS {} ({} files, {})",
        profile.id,
        profile.files.len(),
        format_size(profile.files.iter().map(|file| file.size).sum())
    );
    println!("  license: {}", profile.license);
    println!("  source:  {base}");
    println!("  path:    {}", target.display());
    if let Some(hint) = config_hint(profile, &target) {
        println!("  config:  {hint}");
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
        "{} escapes the download staging directory",
        path.display()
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
        anyhow::anyhow!("unknown model profile {profile_id:?}; run `wrone models list`")
    })?;
    let root = models_root()?;
    let source = source.unwrap_or_else(|| root.join(&profile.id));
    let license_text = match license_file {
        Some(path) => Some(
            fs::read_to_string(&path)
                .with_context(|| format!("cannot read license file {}", path.display()))?,
        ),
        None => None,
    };

    let inspection = inspect_profile(profile, &source, true)?;
    anyhow::ensure!(
        inspection.is_ok(),
        "refusing to bundle {}; source failed verification:\n{}",
        profile.id,
        inspection
            .issues
            .iter()
            .map(|issue| format!("  - {issue}"))
            .collect::<Vec<_>>()
            .join("\n")
    );

    bundle::create_bundle(profile, &source, &output, license_text.as_deref())?;
    println!("bundle created: {}", output.display());
    println!("  profile: {}", profile.id);
    println!("  license: {}", profile.license);
    println!(
        "  files:   {} copied and verified, {}",
        profile.files.len(),
        format_size(profile.files.iter().map(|file| file.size).sum())
    );
    println!("  verify:  wrone models bundle verify {}", output.display());
    println!("  import:  wrone models bundle import {}", output.display());
    println!("  note:    {BUNDLE_LICENSE} records the license; retain the bundle");
    Ok(())
}

fn bundle_verify(path: &Path) -> Result<()> {
    let report = bundle::verify_bundle(path)?;
    println!(
        "PASS {} ({} files, {})",
        report.profile_id,
        report.files,
        format_size(report.size)
    );
    println!("  license: {}", report.license);
    println!("  files:   {}", report.files_dir.display());
    Ok(())
}

fn bundle_import(path: &Path, force: bool) -> Result<()> {
    let report = bundle::verify_bundle(path)?;
    println!(
        "PASS {} bundle ({} files, {})",
        report.profile_id,
        report.files,
        format_size(report.size)
    );
    println!("  license: {}", report.license);
    let source = fs::canonicalize(&report.files_dir).with_context(|| {
        format!(
            "cannot access bundle files directory {}",
            report.files_dir.display()
        )
    })?;
    link_verified(&report.profile, &source, force)
}

fn config_hint(profile: &ModelProfile, target: &Path) -> Option<String> {
    let quoted = shell_quote(target);
    match profile.kind {
        ModelKind::Asr if profile.id.contains("sensevoice") => {
            Some(format!("second pass uses WRONE_ASR_FINAL_DIR={quoted}"))
        }
        ModelKind::Asr => Some(format!("wrone config set asr.model_dir {quoted}")),
        ModelKind::Tts if profile.id.starts_with("tts-qwen3") => Some(format!(
            "HQ TTS (llama.cpp) takes --hq-model/--hq-mmproj; talker dir {quoted}"
        )),
        ModelKind::Tts => Some(format!("wrone config set tts.model_dir {quoted}")),
        ModelKind::Llm => profile.files.first().map(|file| {
            format!(
                "wrone config set llm.model {}",
                shell_quote(&target.join(&file.path))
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
            return "missing (run `wrone models download <profile>`, `import`, or `bundle import`)"
                .to_string();
        }
        if self.issues.is_empty() {
            if self.deep {
                "imported, sha256 verified".to_string()
            } else {
                "imported, sizes match".to_string()
            }
        } else {
            format!("invalid ({} issue(s))", self.issues.len())
        }
    }

    fn checksum_summary(&self) -> String {
        if !self.dir_exists {
            "not checked (missing)".to_string()
        } else if self.issues.is_empty() {
            "verified".to_string()
        } else {
            format!("failed ({} issue(s))", self.issues.len())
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
                inspection
                    .issues
                    .push(format!("{} is not a directory", root.display()));
                return Ok(inspection);
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(inspection),
        Err(err) => {
            return Err(err).with_context(|| format!("cannot inspect {}", root.display()));
        }
    }

    for file in &profile.files {
        let path = root.join(&file.path);
        let metadata = match fs::metadata(&path) {
            Ok(metadata) => metadata,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                inspection.issues.push(format!("missing {}", file.path));
                continue;
            }
            Err(err) => {
                inspection
                    .issues
                    .push(format!("cannot stat {}: {err}", file.path));
                continue;
            }
        };
        if !metadata.is_file() {
            inspection
                .issues
                .push(format!("{} is not a file", file.path));
            continue;
        }
        if metadata.len() != file.size {
            inspection.issues.push(format!(
                "{} has size {} (expected {})",
                file.path,
                metadata.len(),
                file.size
            ));
            continue;
        }
        if deep {
            let actual = sha256_file(&path)?;
            if !actual.eq_ignore_ascii_case(&file.sha256) {
                inspection.issues.push(format!(
                    "{} sha256 is {actual} (expected {})",
                    file.path, file.sha256
                ));
            }
        }
    }
    Ok(inspection)
}

fn sha256_file(path: &Path) -> Result<String> {
    use sha2::{Digest, Sha256};

    let mut file = File::open(path).with_context(|| format!("cannot open {}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1024 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .with_context(|| format!("cannot read {}", path.display()))?;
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
