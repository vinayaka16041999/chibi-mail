use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{MailError, Result};
use crate::types::{Account, Settings};

/// On-disk configuration: accounts + settings, stored as JSON with 0600 perms.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Config {
    #[serde(default)]
    pub accounts: Vec<Account>,
    #[serde(default)]
    pub settings: Settings,
}

impl Config {
    /// Directory where config, database and tokens live.
    pub fn dir() -> PathBuf {
        if let Some(dir) = directories::ProjectDirs::from("app", "chibi", "ChibiMail") {
            let p = dir.data_dir().to_path_buf();
            let _ = fs::create_dir_all(&p);
            return p;
        }
        // Fallback: ~/.config/ChibiMail
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
        let p = PathBuf::from(home).join(".config").join("ChibiMail");
        let _ = fs::create_dir_all(&p);
        p
    }

    pub fn path() -> PathBuf {
        Config::dir().join("config.json")
    }

    pub fn db_path() -> PathBuf {
        Config::dir().join("chibi-mail.db")
    }

    pub fn load() -> Result<Config> {
        let path = Config::path();
        if !path.exists() {
            return Ok(Config::default());
        }
        let raw = fs::read_to_string(&path)
            .map_err(|e| MailError::Config(format!("read {}: {e}", path.display())))?;
        let cfg: Config = serde_json::from_str(&raw)?;
        Ok(cfg)
    }

    pub fn save(&self) -> Result<()> {
        let path = Config::path();
        let raw = serde_json::to_string_pretty(self)?;
        // Write atomically: temp file then rename.
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, raw)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
        }
        fs::rename(&tmp, &path)?;
        Ok(())
    }

    /// Persist a path with restrictive permissions (used for any secret file).
    pub fn write_secret(path: &Path, contents: &str) -> Result<()> {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        fs::write(path, contents)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
        }
        Ok(())
    }
}
