//! Offline model bundles (W-029).
//!
//! A bundle is a self-contained directory with the manifest profile, license
//! record, files and a `SHA256SUMS` file. Creation is atomic: the bundle is
//! assembled in a sibling temporary directory and renamed only after every
//! file has been hashed. Verification never follows symlinks and rejects
//! absolute paths or `..` components.
//!
//! The checksum proves content integrity, not origin authenticity. Release
//! signatures (W-030) cover Wrone artifacts, not third-party model weights.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::error::{Result, WroneError};
use crate::models::{ModelManifest, ModelProfile};

pub const BUNDLE_SCHEMA: &str = "wrone.model-bundle.v1";
pub const BUNDLE_MANIFEST: &str = "bundle.toml";
pub const BUNDLE_SUMS: &str = "SHA256SUMS";
pub const BUNDLE_LICENSE: &str = "LICENSE.txt";
pub const BUNDLE_FILES: &str = "files";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelBundle {
    pub schema: String,
    pub created_unix: u64,
    /// Duplicated at the top level so a human can inspect the bundle without
    /// understanding the nested profile. Must equal `profile.license`.
    pub license: String,
    pub license_file: String,
    pub profile: ModelProfile,
}

#[derive(Debug, Clone)]
pub struct BundleReport {
    pub profile: ModelProfile,
    pub profile_id: String,
    pub license: String,
    pub files: usize,
    pub size: u64,
    pub files_dir: PathBuf,
}

/// Create a bundle from an existing verified model directory.
pub fn create_bundle(
    profile: &ModelProfile,
    source_dir: &Path,
    output: &Path,
    license_text: Option<&str>,
) -> Result<()> {
    validate_profile(profile)?;
    if output.exists() || output.is_symlink() {
        return Err(WroneError::Config(format!(
            "bundle output {} already exists; refusing to overwrite",
            output.display()
        )));
    }
    let source = fs::canonicalize(source_dir).map_err(|err| {
        WroneError::Config(format!(
            "model source {} is not accessible: {err}",
            source_dir.display()
        ))
    })?;
    if !source.is_dir() {
        return Err(WroneError::Config(format!(
            "model source {} is not a directory",
            source.display()
        )));
    }
    if let Some(text) = license_text
        && text.trim().is_empty()
    {
        return Err(WroneError::Config("license text must not be empty".into()));
    }

    let parent = output.parent().ok_or_else(|| {
        WroneError::Config(format!("bundle output {} has no parent", output.display()))
    })?;
    fs::create_dir_all(parent)?;

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    let tmp = parent.join(format!(
        ".{}.tmp-{}-{stamp}",
        output
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("bundle"),
        std::process::id()
    ));
    if tmp.exists() {
        fs::remove_dir_all(&tmp)?;
    }
    fs::create_dir(&tmp)?;
    fs::set_permissions(&tmp, fs::Permissions::from_mode(0o700))?;

    let result = (|| {
        let files_root = tmp.join(BUNDLE_FILES);
        for file in &profile.files {
            let relative = safe_relative(&file.path).ok_or_else(|| {
                WroneError::Config(format!(
                    "model profile {} has unsafe path: {}",
                    profile.id, file.path
                ))
            })?;
            let from = source.join(&relative);
            copy_verified(&from, &files_root.join(relative), file)?;
        }

        let license_body = match license_text {
            Some(text) => text.to_string(),
            None => generated_license(profile),
        };
        write_new(&tmp.join(BUNDLE_LICENSE), license_body.as_bytes())?;

        let bundle = ModelBundle {
            schema: BUNDLE_SCHEMA.to_string(),
            created_unix: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_secs())
                .unwrap_or_default(),
            license: profile.license.clone(),
            license_file: BUNDLE_LICENSE.to_string(),
            profile: profile.clone(),
        };
        let text = toml::to_string(&bundle).map_err(|err| {
            WroneError::Config(format!("cannot serialize bundle manifest: {err}"))
        })?;
        write_new(&tmp.join(BUNDLE_MANIFEST), text.as_bytes())?;

        let sums = bundle_checksums(&tmp, profile)?;
        write_new(&tmp.join(BUNDLE_SUMS), sums.as_bytes())?;

        // Re-verify the completed tree before publishing it.
        verify_bundle(&tmp)?;
        fs::rename(&tmp, output).map_err(|err| {
            WroneError::Config(format!(
                "cannot publish bundle at {}: {err}",
                output.display()
            ))
        })?;
        Ok(())
    })();

    if result.is_err() {
        let _ = fs::remove_dir_all(&tmp);
    }
    result
}

/// Verify a bundle and return its profile and aggregate metadata.
pub fn verify_bundle(bundle_dir: &Path) -> Result<BundleReport> {
    let metadata = fs::symlink_metadata(bundle_dir).map_err(|err| {
        WroneError::Config(format!(
            "cannot access bundle {}: {err}",
            bundle_dir.display()
        ))
    })?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err(WroneError::Config(format!(
            "bundle {} is not a real directory",
            bundle_dir.display()
        )));
    }

    let manifest_path = bundle_dir.join(BUNDLE_MANIFEST);
    require_regular_file(&manifest_path, "bundle manifest")?;
    let text = fs::read_to_string(&manifest_path)?;
    let bundle: ModelBundle = toml::from_str(&text)?;
    if bundle.schema != BUNDLE_SCHEMA {
        return Err(WroneError::Config(format!(
            "unsupported bundle schema {:?} (expected {BUNDLE_SCHEMA})",
            bundle.schema
        )));
    }
    validate_profile(&bundle.profile)?;
    if bundle.license != bundle.profile.license {
        return Err(WroneError::Config(format!(
            "bundle license {:?} does not match profile license {:?}",
            bundle.license, bundle.profile.license
        )));
    }
    let license_file = safe_relative(&bundle.license_file).ok_or_else(|| {
        WroneError::Config(format!(
            "bundle has unsafe license path: {}",
            bundle.license_file
        ))
    })?;
    let license_path = bundle_dir.join(&license_file);
    require_regular_file(&license_path, "bundle license")?;
    if bundle.license_file == BUNDLE_MANIFEST
        || bundle.license_file == BUNDLE_SUMS
        || bundle.license_file.starts_with("files/")
    {
        return Err(WroneError::Config(
            "bundle license path must be its own file".into(),
        ));
    }
    let license_bytes = fs::metadata(&license_path)?.len();
    if license_bytes == 0 {
        return Err(WroneError::Config("bundle license file is empty".into()));
    }

    let mut size = 0u64;
    for file in &bundle.profile.files {
        let relative = safe_relative(&file.path).ok_or_else(|| {
            WroneError::Config(format!(
                "model profile {} has unsafe path: {}",
                bundle.profile.id, file.path
            ))
        })?;
        let path = bundle_dir.join(BUNDLE_FILES).join(relative);
        verify_file(&path, file)?;
        size = size.saturating_add(file.size);
    }

    let sums_path = bundle_dir.join(BUNDLE_SUMS);
    require_regular_file(&sums_path, "bundle checksums")?;
    let sums_text = fs::read_to_string(&sums_path)?;
    let parsed = parse_checksums(&sums_text)?;
    let expected = expected_checksum_paths(&bundle)?;
    if parsed.len() != expected.len() {
        return Err(WroneError::Checksum(format!(
            "bundle SHA256SUMS lists {} file(s), expected {}",
            parsed.len(),
            expected.len()
        )));
    }
    for path in expected {
        let recorded = parsed
            .get(&path)
            .ok_or_else(|| WroneError::Checksum(format!("bundle SHA256SUMS is missing {path}")))?;
        let actual = sha256_file(&bundle_dir.join(&path))?;
        if !recorded.eq_ignore_ascii_case(&actual) {
            return Err(WroneError::Checksum(format!(
                "bundle {path} sha256 is {actual} (SHA256SUMS records {recorded})"
            )));
        }
    }

    Ok(BundleReport {
        profile: bundle.profile.clone(),
        profile_id: bundle.profile.id.clone(),
        license: bundle.license,
        files: bundle.profile.files.len(),
        size,
        files_dir: bundle_dir.join(BUNDLE_FILES),
    })
}

fn validate_profile(profile: &ModelProfile) -> Result<()> {
    ModelManifest {
        version: 1,
        profiles: vec![profile.clone()],
    }
    .validate()?;
    if profile.files.is_empty() {
        return Err(WroneError::Config(format!(
            "model profile {} has no files",
            profile.id
        )));
    }
    for file in &profile.files {
        if safe_relative(&file.path).is_none() {
            return Err(WroneError::Config(format!(
                "model profile {} has unsafe path: {}",
                profile.id, file.path
            )));
        }
    }
    Ok(())
}

fn generated_license(profile: &ModelProfile) -> String {
    format!(
        "License: {}\nModel: {} ({})\nSource: {}\n\n\
         This file records the license identifier from the Wrone model manifest.\n\
         The model files are not redistributed by Wrone; consult the upstream\n\
         source for the full license text.\n",
        profile.license, profile.id, profile.display_name, profile.source_url
    )
}

fn copy_verified(from: &Path, to: &Path, file: &crate::models::ModelFile) -> Result<()> {
    require_regular_file(from, &format!("model file {}", file.path))?;
    let source_hash = sha256_file(from)?;
    if !source_hash.eq_ignore_ascii_case(&file.sha256) {
        return Err(WroneError::Checksum(format!(
            "{} sha256 is {source_hash} (expected {})",
            file.path, file.sha256
        )));
    }
    let source_size = fs::metadata(from)?.len();
    if source_size != file.size {
        return Err(WroneError::Checksum(format!(
            "{} has size {source_size} (expected {})",
            file.path, file.size
        )));
    }
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::copy(from, to)?;
    let copied_hash = sha256_file(to)?;
    if !copied_hash.eq_ignore_ascii_case(&file.sha256) {
        return Err(WroneError::Checksum(format!(
            "bundle copy of {} has sha256 {copied_hash} (expected {})",
            file.path, file.sha256
        )));
    }
    Ok(())
}

fn verify_file(path: &Path, file: &crate::models::ModelFile) -> Result<()> {
    let metadata = fs::symlink_metadata(path)
        .map_err(|err| WroneError::Config(format!("bundle is missing {}: {err}", file.path)))?;
    if metadata.file_type().is_symlink() {
        return Err(WroneError::Config(format!(
            "bundle file {} is a symlink; bundles must be self-contained",
            file.path
        )));
    }
    if !metadata.is_file() {
        return Err(WroneError::Config(format!(
            "bundle file {} is not a regular file",
            file.path
        )));
    }
    if metadata.len() != file.size {
        return Err(WroneError::Checksum(format!(
            "bundle {} has size {} (expected {})",
            file.path,
            metadata.len(),
            file.size
        )));
    }
    let actual = sha256_file(path)?;
    if !actual.eq_ignore_ascii_case(&file.sha256) {
        return Err(WroneError::Checksum(format!(
            "bundle {} sha256 is {actual} (expected {})",
            file.path, file.sha256
        )));
    }
    Ok(())
}

fn require_regular_file(path: &Path, label: &str) -> Result<()> {
    let metadata = fs::symlink_metadata(path).map_err(|err| {
        WroneError::Config(format!("{label} {} is missing: {err}", path.display()))
    })?;
    if metadata.file_type().is_symlink() {
        return Err(WroneError::Config(format!(
            "{label} {} is a symlink",
            path.display()
        )));
    }
    if !metadata.is_file() {
        return Err(WroneError::Config(format!(
            "{label} {} is not a regular file",
            path.display()
        )));
    }
    Ok(())
}

fn bundle_checksums(bundle_dir: &Path, profile: &ModelProfile) -> Result<String> {
    let mut paths = vec![BUNDLE_MANIFEST.to_string(), BUNDLE_LICENSE.to_string()];
    for file in &profile.files {
        paths.push(format!("{BUNDLE_FILES}/{}", file.path));
    }
    paths.sort();
    let mut out = String::new();
    for path in paths {
        let hash = sha256_file(&bundle_dir.join(&path))?;
        out.push_str(&format!("{hash}  {path}\n"));
    }
    Ok(out)
}

fn expected_checksum_paths(bundle: &ModelBundle) -> Result<Vec<String>> {
    let mut paths = vec![BUNDLE_MANIFEST.to_string(), bundle.license_file.clone()];
    for file in &bundle.profile.files {
        paths.push(format!("{BUNDLE_FILES}/{}", file.path));
    }
    paths.sort();
    Ok(paths)
}

fn parse_checksums(text: &str) -> Result<BTreeMap<String, String>> {
    let mut parsed = BTreeMap::new();
    for (index, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let (hash, path) = line.split_once("  ").ok_or_else(|| {
            WroneError::Checksum(format!("malformed SHA256SUMS line {}", index + 1))
        })?;
        if hash.len() != 64 || !hash.chars().all(|ch| ch.is_ascii_hexdigit()) {
            return Err(WroneError::Checksum(format!(
                "invalid SHA256SUMS hash on line {}",
                index + 1
            )));
        }
        if safe_relative(path).is_none() {
            return Err(WroneError::Checksum(format!(
                "unsafe SHA256SUMS path on line {}: {path:?}",
                index + 1
            )));
        }
        if parsed.insert(path.to_string(), hash.to_string()).is_some() {
            return Err(WroneError::Checksum(format!(
                "duplicate SHA256SUMS path: {path}"
            )));
        }
    }
    Ok(parsed)
}

/// Return a normalized relative path, or `None` for absolute paths, `..`,
/// empty components, backslashes or control/whitespace characters.
fn safe_relative(path: &str) -> Option<PathBuf> {
    if path.is_empty() || path.starts_with('/') || path.contains('\\') {
        return None;
    }
    let mut out = PathBuf::new();
    for component in path.split('/') {
        if component.is_empty() || component == "." || component == ".." {
            return None;
        }
        if component
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace())
        {
            return None;
        }
        out.push(component);
    }
    Some(out)
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let mut file = File::options()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|err| WroneError::Config(format!("cannot create {}: {err}", path.display())))?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}

pub fn sha256_file(path: &Path) -> Result<String> {
    use sha2::{Digest, Sha256};

    let mut file = File::open(path)
        .map_err(|err| WroneError::Config(format!("cannot open {}: {err}", path.display())))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1024 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex::encode(hasher.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{ModelFile, ModelKind};

    fn profile() -> ModelProfile {
        ModelProfile {
            id: "asr-test".into(),
            kind: ModelKind::Asr,
            display_name: "Test".into(),
            license: "Apache-2.0".into(),
            source_url: "https://example.invalid/test".into(),
            download_base_url: None,
            runtime: "sherpa-onnx".into(),
            files: vec![ModelFile {
                path: "data.txt".into(),
                sha256: "5891b5b522d5df086d0ff0b110fbd9d21bb4fc7163af34d08286a2e846f6be03".into(),
                size: 6,
            }],
        }
    }

    #[test]
    fn bundle_roundtrip_and_tamper_detection() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source");
        fs::create_dir_all(&source).unwrap();
        fs::write(source.join("data.txt"), b"hello\n").unwrap();
        let output = root.path().join("bundle");

        create_bundle(&profile(), &source, &output, None).unwrap();
        let report = verify_bundle(&output).unwrap();
        assert_eq!(report.profile_id, "asr-test");
        assert_eq!(report.files, 1);

        fs::write(output.join("files/data.txt"), b"jello\n").unwrap();
        assert!(verify_bundle(&output).is_err());
    }

    #[test]
    fn bundle_rejects_symlinked_files() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source");
        fs::create_dir_all(&source).unwrap();
        fs::write(source.join("data.txt"), b"hello\n").unwrap();
        let output = root.path().join("bundle");
        create_bundle(&profile(), &source, &output, None).unwrap();

        fs::remove_file(output.join("files/data.txt")).unwrap();
        std::os::unix::fs::symlink(source.join("data.txt"), output.join("files/data.txt")).unwrap();
        let err = verify_bundle(&output).unwrap_err().to_string();
        assert!(err.contains("symlink"), "{err}");
    }

    #[test]
    fn bundle_refuses_to_overwrite_an_existing_output() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source");
        fs::create_dir_all(&source).unwrap();
        fs::write(source.join("data.txt"), b"hello\n").unwrap();
        let output = root.path().join("bundle");
        fs::create_dir_all(&output).unwrap();
        assert!(create_bundle(&profile(), &source, &output, None).is_err());
    }
}
