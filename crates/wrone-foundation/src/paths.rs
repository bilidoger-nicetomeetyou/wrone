use std::fs;
use std::path::{Path, PathBuf};

use directories::ProjectDirs;

use crate::error::{Result, WroneError};

/// Resolved XDG locations used by Wrone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WronePaths {
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub runtime_dir: PathBuf,
}

impl WronePaths {
    pub fn discover() -> Result<Self> {
        let project = ProjectDirs::from("dev", "wrone", "wrone").ok_or_else(|| {
            WroneError::Config("cannot resolve XDG project directories".to_string())
        })?;

        let runtime_dir = match std::env::var_os("XDG_RUNTIME_DIR") {
            Some(value) if !value.is_empty() => PathBuf::from(value).join("wrone"),
            _ => project.data_dir().join("run"),
        };

        Ok(Self {
            config_dir: project.config_dir().to_path_buf(),
            data_dir: project.data_dir().to_path_buf(),
            cache_dir: project.cache_dir().to_path_buf(),
            runtime_dir,
        })
    }

    /// Create all directories and make the runtime directory private.
    pub fn ensure(&self) -> Result<()> {
        for dir in [
            &self.config_dir,
            &self.data_dir,
            &self.cache_dir,
            &self.runtime_dir,
        ] {
            fs::create_dir_all(dir).map_err(|err| {
                WroneError::Config(format!("cannot create {}: {err}", dir.display()))
            })?;
        }
        set_private_dir(&self.runtime_dir)?;
        Ok(())
    }

    pub fn config_file(&self) -> PathBuf {
        self.config_dir.join("config.toml")
    }

    pub fn models_dir(&self) -> PathBuf {
        self.data_dir.join("models")
    }

    pub fn tts_cache_dir(&self) -> PathBuf {
        self.cache_dir.join("tts")
    }

    pub fn socket_path(&self) -> PathBuf {
        self.runtime_dir.join("daemon.sock")
    }

    pub fn pid_file(&self) -> PathBuf {
        self.runtime_dir.join("daemon.pid")
    }
}

#[cfg(unix)]
fn set_private_dir(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let mut perms = fs::metadata(path)?.permissions();
    perms.set_mode(0o700);
    fs::set_permissions(path, perms)?;
    Ok(())
}

#[cfg(not(unix))]
fn set_private_dir(_path: &Path) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovers_paths_and_builds_children() {
        let paths = WronePaths {
            config_dir: PathBuf::from("/tmp/wrone-config"),
            data_dir: PathBuf::from("/tmp/wrone-data"),
            cache_dir: PathBuf::from("/tmp/wrone-cache"),
            runtime_dir: PathBuf::from("/tmp/wrone-run"),
        };

        assert_eq!(
            paths.config_file(),
            PathBuf::from("/tmp/wrone-config/config.toml")
        );
        assert_eq!(paths.models_dir(), PathBuf::from("/tmp/wrone-data/models"));
        assert_eq!(
            paths.socket_path(),
            PathBuf::from("/tmp/wrone-run/daemon.sock")
        );
    }
}
