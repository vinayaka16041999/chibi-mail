use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{MailError, Result};
use crate::types::{Account, Settings};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Config {
    #[serde(default)]
    pub accounts: Vec<Account>,
    #[serde(default)]
    pub settings: Settings,
}

impl Config {
    pub fn load_from(path: &Path) -> Result<Config> {
        if !path.exists() {
            return Ok(Config::default());
        }
        let raw = fs::read_to_string(path)
            .map_err(|e| MailError::Config(format!("read {}: {e}", path.display())))?;
        Ok(serde_json::from_str(&raw)?)
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let raw = serde_json::to_string_pretty(self)?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, raw)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))?;
        }
        fs::rename(&tmp, path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::Config;
    use crate::types::{AuthKind, Provider, ThemeMode};

    #[test]
    fn saved_gmail_profile_schema_is_compatible() {
        let raw = r#"{
          "accounts": [{
            "access_token": "not-a-real-access-token",
            "auth": "oauth2",
            "display_name": "Test User",
            "email": "test@example.test",
            "id": "test-account",
            "imap_host": "imap.gmail.com",
            "imap_port": 993,
            "provider": "gmail",
            "refresh_token": "not-a-real-refresh-token",
            "signature": "",
            "smtp_host": "smtp.gmail.com",
            "smtp_port": 465,
            "token_expiry": 4102444800
          }],
          "settings": {
            "density_compact": false,
            "oauth_client_id": "not-a-real-client-id",
            "oauth_client_secret": "not-a-real-client-secret",
            "split_pane": true,
            "sync_interval_secs": 120,
            "theme": "system"
          }
        }"#;

        let config: Config = serde_json::from_str(raw).unwrap();
        assert_eq!(config.accounts.len(), 1);
        let account = &config.accounts[0];
        assert!(matches!(account.provider, Provider::Gmail));
        assert!(matches!(account.auth, AuthKind::OAuth2));
        assert_eq!(account.imap_host, "imap.gmail.com");
        assert_eq!(account.imap_port, 993);
        assert_eq!(account.smtp_host, "smtp.gmail.com");
        assert_eq!(account.smtp_port, 465);
        assert!(account.access_token.is_some());
        assert!(account.refresh_token.is_some());
        assert!(matches!(config.settings.theme, ThemeMode::System));
        assert!(config.settings.oauth_client_id.is_some());
        assert!(config.settings.oauth_client_secret.is_some());
    }
}
