use std::sync::Arc;

use lettre::message::header::ContentType;
use lettre::message::Mailbox;
use lettre::transport::smtp::authentication::Credentials;
use lettre::transport::smtp::authentication::Mechanism;
use lettre::transport::smtp::client::Tls;
use lettre::transport::smtp::client::TlsParameters;
use lettre::AsyncSmtpTransport;
use lettre::AsyncTransport;
use lettre::Message;
use lettre::Tokio1Executor;

use crate::error::{MailError, Result};
use crate::mail::auth;
use crate::state::AppState;
use crate::types::Account;
use crate::types::AuthKind;
use crate::types::Draft;

/// Build the MIME message from a draft (with signature + quoting for replies)
/// and send it over the account's SMTP server, authenticating with OAuth2 or
/// the stored password.
pub async fn send(state: Arc<AppState>, draft: Draft) -> Result<()> {
    // Load the account snapshot out of the shared config (lock, clone, unlock).
    let account = {
        let cfg = state.config.lock().unwrap();
        cfg.accounts
            .iter()
            .find(|a| a.id == draft.account_id)
            .cloned()
            .ok_or_else(|| MailError::Smtp(format!("account not found: {}", draft.account_id)))?
    };

    // Valid credential: OAuth2 access token (refreshed if needed) or password.
    let cred = auth::valid_token(&state, &account).await?;

    // Body = draft body (already quoted for replies) + signature, if any.
    let mut body = draft.body.clone();
    if !account.signature.is_empty() {
        body.push_str("\n\n");
        body.push_str(&account.signature);
    }

    let message = build_message(&account, &draft, body)?;
    let transporter = build_transporter(&account, cred)?;

    transporter
        .send(message)
        .await
        .map_err(|e| MailError::Smtp(e.to_string()))?;

    Ok(())
}

/// Assemble the `lettre::Message` from the account (From), the draft
/// (To/Cc/Bcc/Subject/In-Reply-To/References) and the prepared body.
fn build_message(account: &Account, draft: &Draft, body: String) -> Result<Message> {
    let from_address = account
        .email
        .parse::<lettre::Address>()
        .map_err(|e| MailError::Smtp(format!("invalid from address '{}': {e}", account.email)))?;
    let from_name = if account.display_name.trim().is_empty() {
        None
    } else {
        Some(account.display_name.clone())
    };
    let from = Mailbox::new(from_name, from_address);

    let to_addrs = parse_address_list(&draft.to);
    let cc_addrs = parse_address_list(&draft.cc);
    let bcc_addrs = parse_address_list(&draft.bcc);

    if to_addrs.is_empty() && cc_addrs.is_empty() && bcc_addrs.is_empty() {
        return Err(MailError::Smtp("no valid recipients".into()));
    }

    let mut builder = Message::builder()
        .from(from)
        .subject(draft.subject.clone())
        .header(ContentType::TEXT_PLAIN);

    // Threading headers so replies land in the right thread.
    if !draft.in_reply_to.trim().is_empty() {
        builder = builder.in_reply_to(normalize_msg_id(&draft.in_reply_to));
    }
    if !draft.references.is_empty() {
        let refs: Vec<String> = draft
            .references
            .iter()
            .map(|r| normalize_msg_id(r))
            .filter(|r| r.len() > 2)
            .collect();
        if !refs.is_empty() {
            builder = builder.references(refs.join(" "));
        }
    }

    for addr in to_addrs {
        builder = builder.to(Mailbox::from(addr));
    }
    for addr in cc_addrs {
        builder = builder.cc(Mailbox::from(addr));
    }
    for addr in bcc_addrs {
        builder = builder.bcc(Mailbox::from(addr));
    }

    builder
        .body(body)
        .map_err(|e| MailError::Smtp(format!("failed to build message: {e}")))
}

/// Build the async SMTP transporter for the account, choosing implicit TLS
/// (port 465) or STARTTLS (587 and custom ports) and the right auth mechanism.
fn build_transporter(
    account: &Account,
    cred: String,
) -> Result<AsyncSmtpTransport<Tokio1Executor>> {
    let tls_params = TlsParameters::new(account.smtp_host.clone())
        .map_err(|e| MailError::Smtp(format!("TLS setup failed for {}: {e}", account.smtp_host)))?;

    // 465 = implicit TLS (SMTPS wrapper); everything else upgrades via STARTTLS.
    let tls = if account.smtp_port == 465 {
        Tls::Wrapper(tls_params)
    } else {
        Tls::Required(tls_params)
    };

    let credentials = Credentials::new(account.email.clone(), cred);

    let builder =
        AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(account.smtp_host.clone())
            .port(account.smtp_port)
            .tls(tls)
            .credentials(credentials);

    // OAuth2 accounts authenticate with XOAUTH2 (the credential is the access
    // token); password accounts use PLAIN, falling back to LOGIN.
    let builder = if matches!(account.auth, AuthKind::OAuth2) {
        builder.authentication(vec![Mechanism::Xoauth2])
    } else {
        builder.authentication(vec![Mechanism::Plain, Mechanism::Login])
    };

    Ok(builder.build::<Tokio1Executor>())
}

/// Split a comma/semicolon-separated address string into validated `lettre`
/// addresses. Tolerates "Name <email>" entries by extracting the bracketed
/// address; unparseable tokens are skipped.
fn parse_address_list(s: &str) -> Vec<lettre::Address> {
    s.split(|c| c == ',' || c == ';')
        .filter_map(|token| {
            let token = token.trim();
            if token.is_empty() {
                return None;
            }
            let candidate = if let Some(start) = token.find('<') {
                match token.find('>') {
                    Some(end) if end > start => &token[start + 1..end],
                    _ => token,
                }
            } else {
                token
            };
            candidate.trim().parse::<lettre::Address>().ok()
        })
        .collect()
}

/// Ensure a message-id is wrapped in angle brackets, as the In-Reply-To and
/// References headers require. Empty input yields an empty string.
fn normalize_msg_id(id: &str) -> String {
    let id = id.trim();
    if id.is_empty() {
        return String::new();
    }
    if id.starts_with('<') && id.ends_with('>') {
        id.to_string()
    } else {
        format!("<{id}>")
    }
}

#[cfg(test)]
mod tests {
    use super::build_message;
    use crate::types::{Account, AuthKind, Draft, Provider};

    #[test]
    fn builds_rfc822_message_with_recipients_and_thread_headers() {
        let account = Account {
            id: "local".to_string(),
            email: "alice@example.test".to_string(),
            display_name: "Alice".to_string(),
            provider: Provider::Custom,
            imap_host: "127.0.0.1".to_string(),
            imap_port: 143,
            smtp_host: "127.0.0.1".to_string(),
            smtp_port: 2525,
            auth: AuthKind::Password,
            access_token: None,
            refresh_token: None,
            token_expiry: 0,
            password: Some("not-a-real-password".to_string()),
            signature: String::new(),
        };
        let draft = Draft {
            id: String::new(),
            account_id: "local".to_string(),
            to: "Bob <bob@example.test>".to_string(),
            cc: "carol@example.test".to_string(),
            bcc: String::new(),
            subject: "SMTP flow".to_string(),
            body: "Hello from a local test".to_string(),
            in_reply_to: "<original@example.test>".to_string(),
            references: vec!["<root@example.test>".to_string()],
            is_reply: true,
        };
        let message = build_message(&account, &draft, draft.body.clone()).unwrap();
        let raw = String::from_utf8(message.formatted()).unwrap();
        assert!(raw.contains("From: Alice <alice@example.test>"));
        assert!(raw.contains("To: bob@example.test"), "{raw}");
        assert!(raw.contains("Cc: carol@example.test"));
        assert!(raw.contains("Subject: SMTP flow"));
        assert!(raw.contains("In-Reply-To: <original@example.test>"));
        assert!(raw.contains("References: <root@example.test>"));
        assert!(raw.contains("Hello from a local test"));
    }
}
