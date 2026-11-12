use std::collections::HashSet;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{Result, WroneError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelKind {
    Asr,
    Tts,
    Llm,
    Vad,
}

impl ModelKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Asr => "asr",
            Self::Tts => "tts",
            Self::Llm => "llm",
            Self::Vad => "vad",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelFile {
    /// Relative path inside the profile directory.
    pub path: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelProfile {
    pub id: String,
    pub kind: ModelKind,
    pub display_name: String,
    pub license: String,
    pub source_url: String,
    /// Optional HTTPS base for `wrone models download`. When absent, a
    /// ModelScope repository URL is expanded to its `resolve/master` path;
    /// other sources must configure this explicitly (ADR-014).
    #[serde(default)]
    pub download_base_url: Option<String>,
    pub runtime: String,
    #[serde(default)]
    pub files: Vec<ModelFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelManifest {
    pub version: u16,
    #[serde(default)]
    pub profiles: Vec<ModelProfile>,
}

/// Profile IDs become directory names under the models root. Reject anything
/// that could escape that root or name a hidden/special directory.
fn is_safe_profile_id(id: &str) -> bool {
    !id.is_empty()
        && !id.starts_with('.')
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

impl ModelManifest {
    pub fn load(path: &Path) -> Result<Self> {
        let text = fs::read_to_string(path).map_err(|err| {
            WroneError::Config(format!(
                "cannot read model manifest {}: {err}",
                path.display()
            ))
        })?;
        let manifest: Self = toml::from_str(&text)?;
        manifest.validate()?;
        Ok(manifest)
    }

    pub fn validate(&self) -> Result<()> {
        if self.version == 0 {
            return Err(WroneError::Config(
                "model manifest version must be >= 1".into(),
            ));
        }
        let mut ids = HashSet::new();
        for profile in &self.profiles {
            if profile.id.trim().is_empty() {
                return Err(WroneError::Config("model profile id is empty".into()));
            }
            if !is_safe_profile_id(&profile.id) {
                return Err(WroneError::Config(format!(
                    "model profile has unsafe id: {:?}",
                    profile.id
                )));
            }
            if !ids.insert(&profile.id) {
                return Err(WroneError::Config(format!(
                    "duplicate model profile id: {}",
                    profile.id
                )));
            }
            if profile.license.trim().is_empty() {
                return Err(WroneError::Config(format!(
                    "model profile {} has no license",
                    profile.id
                )));
            }
            if let Some(base) = &profile.download_base_url {
                validate_download_base(base)?;
            }
            for file in &profile.files {
                if !is_safe_relative_path(&file.path) {
                    return Err(WroneError::Config(format!(
                        "model profile {} has unsafe path: {}",
                        profile.id, file.path
                    )));
                }
                if file.sha256.len() != 64 || !file.sha256.chars().all(|c| c.is_ascii_hexdigit()) {
                    return Err(WroneError::Checksum(format!(
                        "model profile {} has invalid sha256 for {}",
                        profile.id, file.path
                    )));
                }
                if file.size == 0 {
                    return Err(WroneError::Config(format!(
                        "model profile {} has zero-size file {}",
                        profile.id, file.path
                    )));
                }
            }
        }
        Ok(())
    }

    pub fn find(&self, id: &str) -> Option<&ModelProfile> {
        self.profiles.iter().find(|profile| profile.id == id)
    }

    pub fn by_kind(&self, kind: ModelKind) -> impl Iterator<Item = &ModelProfile> {
        self.profiles
            .iter()
            .filter(move |profile| profile.kind == kind)
    }
}

impl ModelProfile {
    /// Resolve the base URL for model downloads (ADR-014).
    ///
    /// Explicit manifest configuration wins, then `--base-url`, then a
    /// ModelScope repository URL expanded to `resolve/master`. Unknown
    /// sources fail explicitly; Wrone never guesses GitHub asset names.
    pub fn resolved_download_base(&self, override_base: Option<&str>) -> Result<String> {
        let base = if let Some(base) = override_base {
            base.trim().to_string()
        } else if let Some(base) = &self.download_base_url {
            base.trim().to_string()
        } else if self.source_url.contains("modelscope.cn/models/") {
            format!("{}/resolve/master", self.source_url.trim_end_matches('/'))
        } else {
            return Err(WroneError::Unsupported(format!(
                "model profile {} has no download_base_url; pass --base-url, use a mirror, \
                 or use `wrone models import` / an offline bundle",
                self.id
            )));
        };
        validate_download_base(&base)?;
        Ok(base.trim_end_matches('/').to_string())
    }

    /// Build the canonical URL for one manifest file.
    pub fn file_download_url(&self, file: &ModelFile, base: &str) -> Result<String> {
        if !is_safe_relative_path(&file.path) {
            return Err(WroneError::Config(format!(
                "model profile {} has unsafe path: {}",
                self.id, file.path
            )));
        }
        let encoded = file
            .path
            .split('/')
            .map(percent_encode_segment)
            .collect::<Vec<_>>()
            .join("/");
        Ok(format!("{}/{}", base.trim_end_matches('/'), encoded))
    }
}

/// Accept only relative paths with non-empty, non-dot components and no
/// backslashes or whitespace. Model paths become file names and URL segments.
fn is_safe_relative_path(path: &str) -> bool {
    if path.is_empty() || path.starts_with('/') || path.contains('\\') {
        return false;
    }
    path.split('/').all(|component| {
        !component.is_empty()
            && component != "."
            && component != ".."
            && !component
                .chars()
                .any(|ch| ch.is_control() || ch.is_whitespace())
    })
}

/// Download bases are HTTPS-only. Loopback HTTP is the single exception so
/// the default test suite can use a local fixture (ADR-014); it is never a
/// production source.
fn validate_download_base(base: &str) -> Result<()> {
    let base = base.trim();
    if base.is_empty() || base.chars().any(|ch| ch.is_control() || ch.is_whitespace()) {
        return Err(WroneError::Config(format!(
            "invalid model download base URL: {base:?}"
        )));
    }
    let rest = if let Some(rest) = base.strip_prefix("https://") {
        rest
    } else if let Some(rest) = base.strip_prefix("http://") {
        let authority = rest.split('/').next().unwrap_or_default();
        if authority != "127.0.0.1"
            && !authority.starts_with("127.0.0.1:")
            && authority != "[::1]"
            && !authority.starts_with("[::1]:")
        {
            return Err(WroneError::Config(format!(
                "model download base must use HTTPS (loopback HTTP is test-only): {base}"
            )));
        }
        rest
    } else {
        return Err(WroneError::Config(format!(
            "model download base must be an absolute HTTPS URL: {base}"
        )));
    };
    if rest.is_empty() || rest.contains('@') || rest.contains('#') || rest.contains('?') {
        return Err(WroneError::Config(format!(
            "invalid model download base URL: {base}"
        )));
    }
    if rest.split('/').any(|component| component == "..") {
        return Err(WroneError::Config(format!(
            "model download base URL contains a parent segment: {base}"
        )));
    }
    Ok(())
}

fn percent_encode_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID: &str = r#"
version = 1

[[profiles]]
id = "asr-zh-en-streaming"
kind = "asr"
display_name = "Streaming zh-en"
license = "Apache-2.0"
source_url = "https://example.invalid/asr"
runtime = "sherpa-onnx"

[[profiles.files]]
path = "encoder.onnx"
sha256 = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
size = 123
"#;

    #[test]
    fn parses_valid_manifest() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("models.toml");
        fs::write(&path, VALID).unwrap();
        let manifest = ModelManifest::load(&path).unwrap();
        assert_eq!(manifest.profiles.len(), 1);
        assert_eq!(
            manifest.find("asr-zh-en-streaming").unwrap().kind,
            ModelKind::Asr
        );
    }

    #[test]
    fn rejects_unsafe_paths_and_bad_hashes() {
        let mut manifest: ModelManifest = toml::from_str(VALID).unwrap();
        manifest.profiles[0].files[0].path = "../escape.onnx".into();
        assert!(manifest.validate().is_err());

        let mut manifest: ModelManifest = toml::from_str(VALID).unwrap();
        manifest.profiles[0].files[0].sha256 = "short".into();
        assert!(manifest.validate().is_err());
    }

    #[test]
    fn rejects_profile_ids_that_escape_the_models_directory() {
        let mut manifest: ModelManifest = toml::from_str(VALID).unwrap();
        for id in ["../escape", "a/b", ".", "..", ".hidden", ""] {
            manifest.profiles[0].id = id.into();
            assert!(
                manifest.validate().is_err(),
                "profile id {id:?} must be rejected"
            );
        }
    }

    #[test]
    fn rejects_duplicate_ids() {
        let mut manifest: ModelManifest = toml::from_str(VALID).unwrap();
        let mut duplicate = manifest.profiles[0].clone();
        duplicate.display_name = "duplicate".into();
        manifest.profiles.push(duplicate);
        assert!(manifest.validate().is_err());
    }

    #[test]
    fn resolves_modelscope_download_bases_and_encodes_paths() {
        let mut manifest: ModelManifest = toml::from_str(VALID).unwrap();
        let profile = &mut manifest.profiles[0];
        profile.source_url = "https://modelscope.cn/models/owner/model".into();
        profile.files[0].path = "sub-dir/model+name.onnx".into();
        assert_eq!(
            profile.resolved_download_base(None).unwrap(),
            "https://modelscope.cn/models/owner/model/resolve/master"
        );
        assert_eq!(
            profile
                .file_download_url(&profile.files[0], "https://mirror.invalid/base")
                .unwrap(),
            "https://mirror.invalid/base/sub-dir/model%2Bname.onnx"
        );
        assert_eq!(
            profile
                .resolved_download_base(Some("https://mirror.invalid/base/"))
                .unwrap(),
            "https://mirror.invalid/base"
        );
    }

    #[test]
    fn rejects_insecure_or_ambiguous_download_bases() {
        let mut manifest: ModelManifest = toml::from_str(VALID).unwrap();
        manifest.profiles[0].download_base_url = Some("http://example.com/models".into());
        assert!(manifest.validate().is_err());

        manifest.profiles[0].download_base_url = Some("https://user@example.com/models".into());
        assert!(manifest.validate().is_err());

        manifest.profiles[0].download_base_url = Some("https://example.com/../models".into());
        assert!(manifest.validate().is_err());

        manifest.profiles[0].download_base_url = Some("http://127.0.0.1:8080/models".into());
        assert!(manifest.validate().is_ok());
    }

    #[test]
    fn unknown_sources_require_an_explicit_download_base() {
        let manifest: ModelManifest = toml::from_str(VALID).unwrap();
        let err = manifest.profiles[0]
            .resolved_download_base(None)
            .unwrap_err()
            .to_string();
        assert!(err.contains("download_base_url"), "{err}");
    }
}
