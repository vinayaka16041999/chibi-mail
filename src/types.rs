use serde::{Deserialize, Serialize};

/// Return true for an unset or built-in placeholder OAuth client ID.
pub fn is_placeholder_client_id(id: &str) -> bool {
    let id = id.trim().to_ascii_lowercase();
    id.is_empty()
        || id.starts_with("000000000000-placeholdergmail")
        || id.starts_with("000000000000-placeholdermicrosoft")
        || id.contains("placeholder")
}

/// OAuth state kept alongside an account without changing the legacy
/// `Account` struct literal contract used by later milestones.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountAuthMetadata {
    #[serde(default)]
    pub granted_scopes: Vec<String>,
    #[serde(default)]
    pub needs_reconnect: bool,
}

/// A mail provider we know how to configure out of the box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Gmail,
    Outlook,
    /// Any IMAP/SMTP server, configured by hand.
    Custom,
}

impl Provider {
    pub fn label(&self) -> &'static str {
        match self {
            Provider::Gmail => "Gmail",
            Provider::Outlook => "Outlook",
            Provider::Custom => "Custom IMAP",
        }
    }

    /// Default IMAP/SMTP hosts + OAuth client id for a known provider.
    pub fn defaults(&self) -> ProviderDefaults {
        match self {
            Provider::Gmail => ProviderDefaults {
                imap_host: "imap.gmail.com".into(),
                imap_port: 993,
                smtp_host: "smtp.gmail.com".into(),
                smtp_port: 465,
                oauth_client_id: Some(
                    "000000000000-placeholdergmail.apps.googleusercontent.com".into(),
                ),
                supports_oauth: true,
            },
            Provider::Outlook => ProviderDefaults {
                imap_host: "outlook.office365.com".into(),
                imap_port: 993,
                smtp_host: "smtp.office365.com".into(),
                smtp_port: 587,
                oauth_client_id: Some("000000000000-placeholdermicrosoft".into()),
                supports_oauth: true,
            },
            Provider::Custom => ProviderDefaults {
                imap_host: String::new(),
                imap_port: 993,
                smtp_host: String::new(),
                smtp_port: 587,
                oauth_client_id: None,
                supports_oauth: false,
            },
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderDefaults {
    pub imap_host: String,
    pub imap_port: u16,
    pub smtp_host: String,
    pub smtp_port: u16,
    pub oauth_client_id: Option<String>,
    pub supports_oauth: bool,
}

/// How a message was authenticated for IMAP/SMTP.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AuthKind {
    /// OAuth2 access + refresh token (Gmail / Microsoft).
    OAuth2,
    /// App password or plain password over TLS.
    Password,
}

/// One configured mailbox account.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Account {
    pub id: String,
    pub email: String,
    pub display_name: String,
    pub provider: Provider,
    pub imap_host: String,
    pub imap_port: u16,
    pub smtp_host: String,
    pub smtp_port: u16,
    pub auth: AuthKind,
    /// OAuth2 access token (never printed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    /// Unix epoch seconds when access_token expires.
    #[serde(default)]
    pub token_expiry: i64,
    /// Password / app password (never printed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    /// Signature appended to outgoing mail.
    #[serde(default)]
    pub signature: String,
}

impl Account {
    /// A redacted view safe to show in the UI / logs.
    pub fn redacted(&self) -> AccountView {
        AccountView {
            id: self.id.clone(),
            email: self.email.clone(),
            display_name: self.display_name.clone(),
            provider: self.provider,
            auth: self.auth.clone(),
            has_signature: !self.signature.is_empty(),
        }
    }
}

/// Secret-free account summary for the UI.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountView {
    pub id: String,
    pub email: String,
    pub display_name: String,
    pub provider: Provider,
    pub auth: AuthKind,
    pub has_signature: bool,
}

/// Logical folder role, so the UI can show a stable set of mailboxes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MailboxRole {
    Inbox,
    Sent,
    Drafts,
    All,
    Archive,
    Spam,
    Trash,
    Other,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Mailbox {
    /// IMAP folder path, e.g. "INBOX" or "[Gmail]/All Mail".
    pub path: String,
    pub name: String,
    pub role: MailboxRole,
    pub unread: u32,
    pub total: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageSummary {
    pub uid: u32,
    pub thread_id: String,
    pub mailbox: String,
    pub from_name: String,
    pub from_email: String,
    pub to: String,
    pub subject: String,
    pub snippet: String,
    /// RFC 2822 date, rendered by the UI.
    pub date: String,
    pub unread: bool,
    pub flagged: bool,
    pub has_attachment: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Attachment {
    pub part_id: String,
    pub filename: String,
    pub mime: String,
    pub size: u64,
    /// Populated lazily when the message is opened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Vec<u8>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Message {
    pub uid: u32,
    pub thread_id: String,
    pub mailbox: String,
    pub from_name: String,
    pub from_email: String,
    pub to: String,
    pub cc: String,
    pub subject: String,
    pub date: String,
    pub message_id: String,
    pub in_reply_to: String,
    pub references: Vec<String>,
    pub body_text: String,
    /// Sanitized HTML, ready to render.
    pub body_html: String,
    pub attachments: Vec<Attachment>,
    pub unread: bool,
    pub flagged: bool,
}

/// A message being written (new, reply, forward, or a saved draft).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Draft {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub account_id: String,
    #[serde(default)]
    pub to: String,
    #[serde(default)]
    pub cc: String,
    #[serde(default)]
    pub bcc: String,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub in_reply_to: String,
    #[serde(default)]
    pub references: Vec<String>,
    /// True when this draft is a reply/forward and should quote the original.
    #[serde(default)]
    pub is_reply: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: ThemeMode,
    /// Seconds between background syncs.
    pub sync_interval_secs: u64,
    /// Show the reading pane beside the list.
    pub split_pane: bool,
    pub density_compact: bool,
    /// User-supplied OAuth client ID; overrides the built-in placeholder.
    #[serde(default)]
    pub oauth_client_id: Option<String>,
    /// Client secret required by the token endpoint for this client.
    #[serde(default)]
    pub oauth_client_secret: Option<String>,
    #[serde(flatten)]
    pub extra: std::collections::BTreeMap<String, serde_json::Value>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeMode::System,
            sync_interval_secs: 120,
            split_pane: true,
            density_compact: false,
            oauth_client_id: None,
            oauth_client_secret: None,
            extra: std::collections::BTreeMap::new(),
        }
    }
}
