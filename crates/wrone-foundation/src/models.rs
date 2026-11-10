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
            for file in &profile.files {
                if file.path.starts_with('/') || file.path.contains("..") {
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
}
