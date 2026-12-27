use std::sync::Arc;

use tokio::task;

use crate::error::{MailError, Result};
use crate::mail::{auth, mime};
use crate::state::AppState;
use crate::types::{Account, AuthKind, Mailbox, MailboxRole, Message, MessageSummary};

/// Type alias for the IMAP session after TLS connection.
type ImapSession = imap::Session<native_tls::TlsStream<std::net::TcpStream>>;

/// XOAUTH2 authenticator for IMAP.
///
/// The imap crate's `do_auth_handshake` base64-encodes the return value of `process()`,
/// so we return the raw (unencoded) XOAUTH2 initial-response string.
struct Xoauth2 {
    user: String,
    token: String,
}

impl imap::Authenticator for Xoauth2 {
    type Response = Vec<u8>;

    fn process(&self, _challenge: &[u8]) -> Vec<u8> {
        // RFC 7628: user={username}\0auth=Bearer {token}\0\0
        format!("user={}\x01auth=Bearer {}\x01\x01", self.user, self.token).into_bytes()
    }
}

/// Load an account by ID from the config.
fn load_account(state: &AppState, account_id: &str) -> Result<Account> {
    let cfg = state.config.lock().unwrap();
    cfg.accounts
        .iter()
        .find(|a| a.id == account_id)
        .cloned()
        .ok_or_else(|| MailError::Config(format!("account not found: {account_id}")))
}

/// Connect + authenticate, run a closure with the session, then logout.
///
/// Handles both OAuth2 (XOAUTH2) and password authentication based on the account's auth kind.
fn with_imap<F, T>(account: &Account, token: &str, f: F) -> Result<T>
where
    F: FnOnce(&mut ImapSession) -> Result<T>,
{
    let tls = native_tls::TlsConnector::builder()
        .build()
        .map_err(|e| MailError::Imap(format!("TLS setup: {e}")))?;

    let host = account.imap_host.as_str();
    let port = account.imap_port;

    let client = imap::connect((host, port), host, &tls)
        .map_err(|e| MailError::Imap(format!("connect {host}:{port}: {e}")))?;
    eprintln!("[chibi-mail] with_imap: connected to {host}:{port}");

    let mut session = match &account.auth {
        AuthKind::OAuth2 => {
            let auth = Xoauth2 {
                user: account.email.clone(),
                token: token.to_string(),
            };
            client
                .authenticate("XOAUTH2", &auth)
                .map_err(|(e, _)| MailError::Imap(format!("XOAUTH2: {e}")))?
        }
        AuthKind::Password => {
            let pass = account.password.as_deref().unwrap_or(token);
            client
                .login(&account.email, pass)
                .map_err(|(e, _)| MailError::Imap(format!("login: {e}")))?
        }
    };
    eprintln!("[chibi-mail] with_imap: authenticated");

    let result = f(&mut session)?;

    // Best-effort logout; ignore errors.
    let _ = session.logout();

    Ok(result)
}

/// Infer the mailbox role from its path (case-insensitive).
fn infer_role(path: &str) -> MailboxRole {
    let lower = path.to_lowercase();
    if lower == "inbox" {
        MailboxRole::Inbox
    } else if lower.contains("sent") || lower.contains("[gmail]/sent mail") {
        MailboxRole::Sent
    } else if lower.contains("draft") {
        MailboxRole::Drafts
    } else if lower.contains("[gmail]/all mail") || lower == "all" {
        MailboxRole::All
    } else if lower.contains("archive") {
        MailboxRole::Archive
    } else if lower.contains("spam") || lower.contains("junk") {
        MailboxRole::Spam
    } else if lower.contains("trash") || lower.contains("deleted") {
        MailboxRole::Trash
    } else {
        MailboxRole::Other
    }
}

/// Extract a display name from a mailbox path (last component after delimiter).
fn display_name(path: &str) -> String {
    // Try common delimiters: /, ., or the full path if no delimiter.
    if let Some(pos) = path.rfind('/') {
        path[pos + 1..].to_string()
    } else if let Some(pos) = path.rfind('.') {
        path[pos + 1..].to_string()
    } else {
        path.to_string()
    }
}

/// Parse a header section and build a MessageSummary.
fn parse_summary(
    header_bytes: &[u8],
    uid: u32,
    mailbox: &str,
    flags: &[imap::types::Flag<'_>],
) -> Result<MessageSummary> {
    let parsed = mime::parse(header_bytes)?;

    let unread = !flags.iter().any(|f| matches!(f, imap::types::Flag::Seen));
    let flagged = flags
        .iter()
        .any(|f| matches!(f, imap::types::Flag::Flagged));

    Ok(MessageSummary {
        uid,
        thread_id: parsed.thread_id,
        mailbox: mailbox.to_string(),
        from_name: parsed.from_name,
        from_email: parsed.from_email,
        to: parsed.to,
        subject: parsed.subject,
        snippet: String::new(), // Don't fetch body for list view
        date: parsed.date,
        unread,
        flagged,
        has_attachment: false, // Don't check for attachments in list view
    })
}

pub async fn list_mailboxes(state: Arc<AppState>, account_id: String) -> Result<Vec<Mailbox>> {
    let account = load_account(&state, &account_id)?;
    let token = auth::valid_token(&state, &account).await?;
    eprintln!("[chibi-mail] list_mailboxes: token ok, connecting…");

    let result = task::spawn_blocking(move || {
        with_imap(&account, &token, |session| {
            let names = session
                .list(None, Some("*"))
                .map_err(|e| MailError::Imap(format!("LIST: {e}")))?;

            let mut mailboxes = Vec::new();
            for name in names.iter() {
                let path = name.name().to_string();

                // Best-effort status query; ignore errors.
                let (unread, total) = match session.status(&path, "(MESSAGES UNSEEN)") {
                    Ok(mb) => (mb.unseen.unwrap_or(0), mb.exists),
                    Err(_) => (0, 0),
                };

                mailboxes.push(Mailbox {
                    name: display_name(&path),
                    path: path.clone(),
                    role: infer_role(&path),
                    unread,
                    total,
                });
            }

            Ok(mailboxes)
        })
    })
    .await
    .map_err(|e| MailError::Other(format!("task join: {e}")))?;
    match &result {
        Ok(m) => eprintln!("[chibi-mail] list_mailboxes ok: {} mailboxes", m.len()),
        Err(e) => eprintln!("[chibi-mail] list_mailboxes err: {e}"),
    }
    result
}

pub async fn list_messages(
    state: Arc<AppState>,
    account_id: String,
    mailbox: String,
    limit: u32,
    offset: u32,
) -> Result<Vec<MessageSummary>> {
    let account = load_account(&state, &account_id)?;
    let token = auth::valid_token(&state, &account).await?;

    task::spawn_blocking(move || {
        with_imap(&account, &token, |session| {
            session
                .select(&mailbox)
                .map_err(|e| MailError::Imap(format!("SELECT {mailbox}: {e}")))?;

            // Get all UIDs, sort descending (most recent first).
            let mut uids: Vec<u32> = session
                .uid_search("ALL")
                .map_err(|e| MailError::Imap(format!("SEARCH ALL: {e}")))?
                .into_iter()
                .collect();
            uids.sort_unstable_by(|a, b| b.cmp(a));

            // Apply offset and limit.
            let uids_slice = uids
                .iter()
                .skip(offset as usize)
                .take(limit as usize)
                .copied()
                .collect::<Vec<_>>();

            if uids_slice.is_empty() {
                return Ok(vec![]);
            }

            // Build UID set string for batch fetch.
            let uid_set = uids_slice
                .iter()
                .map(|u| u.to_string())
                .collect::<Vec<_>>()
                .join(",");

            let fetches = session.uid_fetch(&uid_set, "RFC822.HEADER").map_err(|e| {
                eprintln!("[chibi-mail] uid_fetch err: {e:?}");
                MailError::Imap(format!("FETCH headers: {e}"))
            })?;

            let mut summaries = Vec::new();
            for fetch in fetches.iter() {
                let uid = fetch.uid.unwrap_or(0);
                let header_bytes = fetch.header().unwrap_or(&[]);
                let flags = fetch.flags();

                summaries.push(parse_summary(header_bytes, uid, &mailbox, flags)?);
            }
            eprintln!("[chibi-mail] list_messages: {} summaries", summaries.len());

            Ok(summaries)
        })
    })
    .await
    .map_err(|e| MailError::Other(format!("task join: {e}")))?
}

pub async fn fetch_message(
    state: Arc<AppState>,
    account_id: String,
    mailbox: String,
    uid: u32,
) -> Result<Message> {
    let account = load_account(&state, &account_id)?;
    let token = auth::valid_token(&state, &account).await?;

    task::spawn_blocking(move || {
        with_imap(&account, &token, |session| {
            session
                .select(&mailbox)
                .map_err(|e| MailError::Imap(format!("SELECT {mailbox}: {e}")))?;

            let uid_str = uid.to_string();
            let fetches = session
                .uid_fetch(&uid_str, "RFC822 FLAGS")
                .map_err(|e| MailError::Imap(format!("FETCH {uid}: {e}")))?;

            let fetch = fetches
                .into_iter()
                .next()
                .ok_or_else(|| MailError::Imap(format!("message {uid} not found")))?;

            let body = fetch
                .body()
                .ok_or_else(|| MailError::Imap(format!("no body for {uid}")))?;

            let parsed = mime::parse(body)?;
            debug_assert!(parsed.has_attachment || parsed.attachments.is_empty());

            let unread = !fetch
                .flags()
                .iter()
                .any(|f| matches!(f, imap::types::Flag::Seen));
            let flagged = fetch
                .flags()
                .iter()
                .any(|f| matches!(f, imap::types::Flag::Flagged));

            Ok(Message {
                uid,
                thread_id: parsed.thread_id,
                mailbox: mailbox.clone(),
                from_name: parsed.from_name,
                from_email: parsed.from_email,
                to: parsed.to,
                cc: parsed.cc,
                subject: parsed.subject,
                date: parsed.date,
                message_id: parsed.message_id,
                in_reply_to: parsed.in_reply_to,
                references: parsed.references,
                body_text: parsed.body_text,
                body_html: parsed.body_html,
                attachments: parsed.attachments,
                unread,
                flagged,
            })
        })
    })
    .await
    .map_err(|e| MailError::Other(format!("task join: {e}")))?
}

/// Set a flag on a message.
///
/// `flag` is one of "Seen" or "Flagged".
/// `value` is true to add the flag, false to remove it.
pub async fn set_flag(
    state: Arc<AppState>,
    account_id: String,
    mailbox: String,
    uid: u32,
    flag: &str,
    value: bool,
) -> Result<()> {
    let account = load_account(&state, &account_id)?;
    let token = auth::valid_token(&state, &account).await?;

    // Convert flag name to IMAP flag syntax.
    let flag_str = match flag {
        "Seen" => "\\Seen",
        "Flagged" => "\\Flagged",
        _ => return Err(MailError::Imap(format!("unknown flag: {flag}"))),
    };

    let op = if value { "+" } else { "-" };
    let query = format!("{op}FLAGS.SILENT {flag_str}");
    let uid_str = uid.to_string();
    let flag_owned = flag.to_string();

    task::spawn_blocking(move || {
        with_imap(&account, &token, |session| {
            session
                .select(&mailbox)
                .map_err(|e| MailError::Imap(format!("SELECT {mailbox}: {e}")))?;

            session
                .uid_store(&uid_str, &query)
                .map_err(|e| MailError::Imap(format!("STORE {uid} {flag_owned}: {e}")))?;

            Ok(())
        })
    })
    .await
    .map_err(|e| MailError::Other(format!("task join: {e}")))?
}

/// Move a message from one mailbox to another.
///
/// Uses copy + delete for reliability (some servers don't support UID MOVE).
pub async fn move_message(
    state: Arc<AppState>,
    account_id: String,
    uid: u32,
    from: String,
    to: String,
) -> Result<()> {
    let account = load_account(&state, &account_id)?;
    let token = auth::valid_token(&state, &account).await?;

    let uid_str = uid.to_string();

    task::spawn_blocking(move || {
        with_imap(&account, &token, |session| {
            session
                .select(&from)
                .map_err(|e| MailError::Imap(format!("SELECT {from}: {e}")))?;

            // Copy to destination.
            session
                .uid_copy(&uid_str, &to)
                .map_err(|e| MailError::Imap(format!("COPY {uid} to {to}: {e}")))?;

            // Mark as deleted in source.
            session
                .uid_store(&uid_str, "+FLAGS.SILENT \\Deleted")
                .map_err(|e| MailError::Imap(format!("STORE {uid} +Deleted: {e}")))?;

            // Expunge to remove the deleted message.
            session
                .expunge()
                .map_err(|e| MailError::Imap(format!("EXPUNGE: {e}")))?;

            Ok(())
        })
    })
    .await
    .map_err(|e| MailError::Other(format!("task join: {e}")))?
}

/// Delete a message (mark as deleted + expunge).
#[allow(dead_code)]
pub async fn delete_message(
    state: Arc<AppState>,
    account_id: String,
    mailbox: String,
    uid: u32,
) -> Result<()> {
    let account = load_account(&state, &account_id)?;
    let token = auth::valid_token(&state, &account).await?;

    let uid_str = uid.to_string();

    task::spawn_blocking(move || {
        with_imap(&account, &token, |session| {
            session
                .select(&mailbox)
                .map_err(|e| MailError::Imap(format!("SELECT {mailbox}: {e}")))?;

            session
                .uid_store(&uid_str, "+FLAGS.SILENT \\Deleted")
                .map_err(|e| MailError::Imap(format!("STORE {uid} +Deleted: {e}")))?;

            session
                .expunge()
                .map_err(|e| MailError::Imap(format!("EXPUNGE: {e}")))?;

            Ok(())
        })
    })
    .await
    .map_err(|e| MailError::Other(format!("task join: {e}")))?
}

/// Search for messages matching a query.
///
/// Searches in INBOX and returns up to 50 most recent matches.
pub async fn search(
    state: Arc<AppState>,
    account_id: String,
    query: String,
) -> Result<Vec<MessageSummary>> {
    let account = load_account(&state, &account_id)?;
    let token = auth::valid_token(&state, &account).await?;

    task::spawn_blocking(move || {
        with_imap(&account, &token, |session| {
            session
                .select("INBOX")
                .map_err(|e| MailError::Imap(format!("SELECT INBOX: {e}")))?;

            // Search for matching UIDs.
            let mut uids: Vec<u32> = session
                .uid_search(&query)
                .map_err(|e| MailError::Imap(format!("SEARCH {query}: {e}")))?
                .into_iter()
                .collect();
            uids.sort_unstable_by(|a, b| b.cmp(a));

            // Limit to 50 most recent.
            uids.truncate(50);

            if uids.is_empty() {
                return Ok(vec![]);
            }

            // Build UID set string for batch fetch.
            let uid_set = uids
                .iter()
                .map(|u| u.to_string())
                .collect::<Vec<_>>()
                .join(",");

            let fetches = session.uid_fetch(&uid_set, "RFC822.HEADER").map_err(|e| {
                eprintln!("[chibi-mail] uid_fetch err: {e:?}");
                MailError::Imap(format!("FETCH headers: {e}"))
            })?;

            let mut summaries = Vec::new();
            for fetch in fetches.iter() {
                let uid = fetch.uid.unwrap_or(0);
                let header_bytes = fetch.header().unwrap_or(&[]);
                let flags = fetch.flags();

                summaries.push(parse_summary(header_bytes, uid, "INBOX", flags)?);
            }

            Ok(summaries)
        })
    })
    .await
    .map_err(|e| MailError::Other(format!("task join: {e}")))?
}

/// Sync recent mail for an account.
///
/// For v1, this is a simple validation: connect, auth, select INBOX, noop.
/// Future versions can cache messages in the local database.
#[allow(dead_code)]
pub async fn sync(state: Arc<AppState>, account_id: String) -> Result<()> {
    let account = load_account(&state, &account_id)?;
    let token = auth::valid_token(&state, &account).await?;

    task::spawn_blocking(move || {
        with_imap(&account, &token, |session| {
            session
                .select("INBOX")
                .map_err(|e| MailError::Imap(format!("SELECT INBOX: {e}")))?;

            session
                .noop()
                .map_err(|e| MailError::Imap(format!("NOOP: {e}")))?;

            Ok(())
        })
    })
    .await
    .map_err(|e| MailError::Other(format!("task join: {e}")))?
}

#[cfg(test)]
mod tests {
    use super::{infer_role, parse_summary, Xoauth2};
    use crate::types::MailboxRole;
    use imap::types::Flag;
    use imap::Authenticator as _;

    #[test]
    fn xoauth2_response_uses_rfc7628_delimiters() {
        let auth = Xoauth2 {
            user: "test@example.test".to_string(),
            token: "not-a-real-token".to_string(),
        };
        let response = auth.process(&[]);
        assert_eq!(
            String::from_utf8(response).unwrap(),
            "user=test@example.test\x01auth=Bearer not-a-real-token\x01\x01"
        );
    }

    #[test]
    fn imap_header_and_flags_become_a_summary() {
        let raw = b"From: Alice <alice@example.test>\r\n\
To: Bob <bob@example.test>\r\n\
Subject: IMAP flow\r\n\
Date: Sun, 27 Dec 2026 07:00:00 +0000\r\n\
Message-ID: <imap@example.test>\r\n\r\n";
        let summary = parse_summary(raw, 42, "INBOX", &[Flag::Seen, Flag::Flagged]).unwrap();
        assert_eq!(summary.uid, 42);
        assert_eq!(summary.subject, "IMAP flow");
        assert_eq!(summary.from_email, "alice@example.test");
        assert!(!summary.unread);
        assert!(summary.flagged);
    }

    #[test]
    fn gmail_mailbox_roles_are_recognized() {
        assert_eq!(infer_role("[Gmail]/All Mail"), MailboxRole::All);
        assert_eq!(infer_role("[Gmail]/Sent Mail"), MailboxRole::Sent);
        assert_eq!(infer_role("INBOX"), MailboxRole::Inbox);
    }
}
