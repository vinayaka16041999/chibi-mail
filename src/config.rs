use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{MailError, Result};
use crate::types::{Account, AccountAuthMetadata, Settings};

#[derive(Debug, Clone, Default)]
pub struct Config {
    pub accounts: Vec<Account>,
    pub settings: Settings,
    pub extra: BTreeMap<String, Value>,
    pub account_auth: BTreeMap<String, AccountAuthMetadata>,
    pub account_extra: BTreeMap<String, BTreeMap<String, Value>>,
}

#[derive(Serialize)]
struct ConfigRef<'a> {
    accounts: &'a [Account],
    settings: &'a Settings,
    #[serde(flatten)]
    extra: &'a BTreeMap<String, Value>,
}

impl Serialize for Config {
    fn serialize<S>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        let fields = ConfigRef {
            accounts: &self.accounts,
            settings: &self.settings,
            extra: &self.extra,
        };
        let mut value = serde_json::to_value(fields).map_err(serde::ser::Error::custom)?;
        inject_account_metadata(&mut value, &self.account_auth, &self.account_extra);
        value.serialize(serializer)
    }
}

fn inject_account_metadata(
    value: &mut Value,
    metadata: &BTreeMap<String, AccountAuthMetadata>,
    extra: &BTreeMap<String, BTreeMap<String, Value>>,
) {
    let Some(accounts) = value.get_mut("accounts").and_then(Value::as_array_mut) else {
        return;
    };
    for account in accounts {
        let Some(id) = account
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_string)
        else {
            continue;
        };
        let Some(object) = account.as_object_mut() else {
            continue;
        };
        if let Some(fields) = extra.get(&id) {
            for (key, value) in fields {
                object.insert(key.clone(), value.clone());
            }
        }
        if let Some(metadata) = metadata.get(&id) {
            object.insert(
                "granted_scopes".to_string(),
                Value::Array(
                    metadata
                        .granted_scopes
                        .iter()
                        .cloned()
                        .map(Value::String)
                        .collect(),
                ),
            );
            object.insert(
                "needs_reconnect".to_string(),
                Value::Bool(metadata.needs_reconnect),
            );
        }
    }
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

    pub fn auth_metadata(&self, account_id: &str) -> AccountAuthMetadata {
        self.account_auth
            .get(account_id)
            .cloned()
            .unwrap_or_default()
    }

    pub fn has_auth_metadata(&self, account_id: &str) -> bool {
        self.account_auth.contains_key(account_id)
    }

    pub fn set_auth_metadata(
        &mut self,
        account_id: impl Into<String>,
        metadata: AccountAuthMetadata,
    ) {
        self.account_auth.insert(account_id.into(), metadata);
    }

    pub fn clear_auth_metadata(&mut self, account_id: &str) {
        self.account_auth.remove(account_id);
    }

    pub fn granted_scopes(&self, account_id: &str) -> Vec<String> {
        self.auth_metadata(account_id).granted_scopes
    }

    pub fn needs_reconnect(&self, account_id: &str) -> bool {
        self.auth_metadata(account_id).needs_reconnect
    }
}

#[derive(Deserialize)]
struct ConfigFields {
    #[serde(default)]
    accounts: Vec<Account>,
    #[serde(default)]
    settings: Settings,
    #[serde(flatten)]
    extra: BTreeMap<String, Value>,
}

impl<'de> Deserialize<'de> for Config {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = Value::deserialize(deserializer)?;
        let fields = ConfigFields::deserialize(value.clone()).map_err(serde::de::Error::custom)?;
        let mut config = Config {
            accounts: fields.accounts,
            settings: fields.settings,
            extra: fields.extra,
            account_auth: BTreeMap::new(),
            account_extra: BTreeMap::new(),
        };
        if let Some(accounts) = value.get("accounts").and_then(Value::as_array) {
            for account in accounts {
                let Some(id) = account.get("id").and_then(Value::as_str) else {
                    continue;
                };
                let mut unknown = BTreeMap::new();
                if let Some(object) = account.as_object() {
                    for (key, value) in object {
                        if !is_known_account_field(key)
                            && key != "granted_scopes"
                            && key != "needs_reconnect"
                        {
                            unknown.insert(key.clone(), value.clone());
                        }
                    }
                }
                if !unknown.is_empty() {
                    config.account_extra.insert(id.to_string(), unknown);
                }
                let mut metadata = AccountAuthMetadata::default();
                let mut present = false;
                if let Some(scopes) = account.get("granted_scopes") {
                    metadata.granted_scopes = parse_scopes(scopes);
                    present = true;
                }
                if let Some(needs_reconnect) =
                    account.get("needs_reconnect").and_then(Value::as_bool)
                {
                    metadata.needs_reconnect = needs_reconnect;
                    present = true;
                }
                if present {
                    config.account_auth.insert(id.to_string(), metadata);
                }
            }
        }
        Ok(config)
    }
}

fn is_known_account_field(field: &str) -> bool {
    matches!(
        field,
        "id" | "email"
            | "display_name"
            | "provider"
            | "imap_host"
            | "imap_port"
            | "smtp_host"
            | "smtp_port"
            | "auth"
            | "access_token"
            | "refresh_token"
            | "token_expiry"
            | "password"
            | "signature"
    )
}

fn parse_scopes(value: &Value) -> Vec<String> {
    match value {
        Value::Array(scopes) => scopes
            .iter()
            .filter_map(Value::as_str)
            .flat_map(|scope| scope.split_whitespace())
            .map(str::to_string)
            .collect(),
        Value::String(scopes) => scopes.split_whitespace().map(str::to_string).collect(),
        _ => Vec::new(),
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

    #[test]
    fn auth_metadata_and_unknown_settings_survive_round_trip() {
        let raw = r#"{
          "accounts": [{
            "id": "a", "email": "a@example.test", "display_name": "",
            "provider": "gmail", "imap_host": "imap.gmail.com", "imap_port": 993,
            "smtp_host": "smtp.gmail.com", "smtp_port": 465, "auth": "oauth2",
            "granted_scopes": "openid https://mail.google.com/",
            "needs_reconnect": true,
            "future_account_field": {"keep": true}
          }],
          "settings": {"future_nested": true},
          "future_setting": {"preserved": true}
        }"#;
        let config: Config = serde_json::from_str(raw).unwrap();
        assert_eq!(
            config.granted_scopes("a"),
            vec!["openid".to_string(), "https://mail.google.com/".to_string()]
        );
        assert!(config.needs_reconnect("a"));
        let path = std::env::temp_dir().join(format!(
            "chibi-mail-config-test-{}.json",
            std::process::id()
        ));
        config.save_to(&path).unwrap();
        let saved: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved["future_setting"]["preserved"], true);
        assert_eq!(saved["settings"]["future_nested"], true);
        assert_eq!(saved["accounts"][0]["needs_reconnect"], true);
        assert_eq!(saved["accounts"][0]["future_account_field"]["keep"], true);
        let direct = serde_json::to_value(&config).unwrap();
        assert_eq!(direct["accounts"][0]["future_account_field"]["keep"], true);
        let loaded = Config::load_from(&path).unwrap();
        assert!(loaded.needs_reconnect("a"));
        let _ = std::fs::remove_file(path);
    }
}
