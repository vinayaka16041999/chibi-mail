use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex};

use tokio::task;

use crate::error::{MailError, Result};
use crate::mail::{auth, mime};
use crate::state::AppState;
use crate::types::{Account, AuthKind, Mailbox, MailboxRole, Message, MessageSummary};

/// Type alias for the IMAP session after TLS connection.
pub type ImapSession = imap::Session<native_tls::TlsStream<TcpStream>>;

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

fn finish_imap<S, F, T>(mut session: imap::Session<S>, f: F) -> Result<T>
where
    S: Read + Write,
    F: FnOnce(&mut imap::Session<S>) -> Result<T>,
{
    let result = f(&mut session);
    let _ = session.logout();
    result
}

fn authenticate_client<S>(
    client: imap::Client<S>,
    account: &Account,
    token: &str,
) -> Result<imap::Session<S>>
where
    S: Read + Write,
{
    match &account.auth {
        AuthKind::OAuth2 => {
            let auth = Xoauth2 {
                user: account.email.clone(),
                token: token.to_string(),
            };
            client
                .authenticate("XOAUTH2", &auth)
                .map_err(|(e, _)| MailError::Imap(format!("XOAUTH2: {e}")))
        }
        AuthKind::Password => {
            let pass = account.password.as_deref().unwrap_or(token);
            client
                .login(&account.email, pass)
                .map_err(|(e, _)| MailError::Imap(format!("login: {e}")))
        }
    }
}

/// Connect + authenticate, run a closure with the session, then logout.
fn with_imap<F, T>(account: &Account, token: &str, f: F) -> Result<T>
where
    F: FnOnce(&mut ImapSession) -> Result<T>,
{
    let tls = native_tls::TlsConnector::builder()
        .build()
        .map_err(|e| MailError::Imap(format!("TLS setup: {e}")))?;
    let host = account.imap_host.as_str();
    let client = imap::connect((host, account.imap_port), host, &tls)
        .map_err(|e| MailError::Imap(format!("connect {host}:{}: {e}", account.imap_port)))?;
    let session = authenticate_client(client, account, token)?;
    finish_imap(session, f)
}

/// Run an operation over an already authenticated session.
pub fn with_imap_session<S, F, T>(session: imap::Session<S>, f: F) -> Result<T>
where
    S: Read + Write,
    F: FnOnce(&mut imap::Session<S>) -> Result<T>,
{
    finish_imap(session, f)
}

/// Plain-TCP variant useful for local IMAP servers and protocol tests.
pub fn with_plain_imap<F, T>(account: &Account, token: &str, f: F) -> Result<T>
where
    F: FnOnce(&mut imap::Session<TcpStream>) -> Result<T>,
{
    let stream = TcpStream::connect((account.imap_host.as_str(), account.imap_port))
        .map_err(|e| MailError::Imap(format!("connect IMAP: {e}")))?;
    let mut client = imap::Client::new(stream);
    client
        .read_greeting()
        .map_err(|e| MailError::Imap(format!("IMAP greeting: {e}")))?;
    let session = authenticate_client(client, account, token)?;
    finish_imap(session, f)
}

pub fn is_authentication_failure_message(message: &str) -> bool {
    let message = message.to_ascii_lowercase();
    [
        "xoauth",
        "authenticationfailed",
        "authentication failed",
        "invalid credentials",
        "invalid credential",
        "auth failed",
    ]
    .iter()
    .any(|needle| message.contains(needle))
}

fn classified_error(error: MailError) -> MailError {
    let message = error.to_string();
    let mut kind = auth::classify_auth_error(&message);
    if kind == auth::AuthErrorKind::Other && is_authentication_failure_message(&message) {
        kind = auth::AuthErrorKind::ExpiredOrRevoked;
    }
    if matches!(
        kind,
        auth::AuthErrorKind::MissingMailScope | auth::AuthErrorKind::ExpiredOrRevoked
    ) && !message.starts_with(&format!("{kind:?}:"))
    {
        MailError::Auth(format!("{kind:?}: {message}"))
    } else {
        error
    }
}

/// Run an operation with one forced-token refresh after an authentication failure.
/// The token and refresh closures make the retry policy testable without a network.
pub async fn run_with_retry<VT, RT, Op, VTf, RTf, OpFut, T>(
    can_refresh: bool,
    mut valid_token: VT,
    mut refresh_token: RT,
    mut operation: Op,
) -> Result<T>
where
    VT: FnMut() -> VTf + Send,
    RT: FnMut() -> RTf + Send,
    Op: FnMut(String) -> OpFut + Send,
    VTf: std::future::Future<Output = Result<String>> + Send,
    RTf: std::future::Future<Output = Result<String>> + Send,
    OpFut: std::future::Future<Output = Result<T>> + Send,
    T: Send,
{
    let token = valid_token().await.map_err(classified_error)?;
    match operation(token).await {
        Ok(value) => Ok(value),
        Err(error)
            if can_refresh
                && is_authentication_failure_message(&error.to_string())
                && auth::classify_auth_error(&error.to_string())
                    != auth::AuthErrorKind::MissingMailScope =>
        {
            let refreshed = refresh_token().await.map_err(classified_error)?;
            operation(refreshed).await.map_err(classified_error)
        }
        Err(error) => Err(classified_error(error)),
    }
}

pub async fn run_with_auth_retry<F, Fut, T>(
    state: Arc<AppState>,
    account: Account,
    operation: F,
) -> Result<T>
where
    F: FnMut(String) -> Fut + Send,
    Fut: std::future::Future<Output = Result<T>> + Send,
    T: Send,
{
    let can_refresh = matches!(account.auth, AuthKind::OAuth2);
    run_with_retry(
        can_refresh,
        || auth::valid_token(&state, &account),
        || auth::force_refresh_and_get_token(&state, &account),
        operation,
    )
    .await
}

async fn run_imap_attempt<F, T>(
    account: Account,
    token: String,
    operation: Arc<Mutex<F>>,
) -> Result<T>
where
    F: FnMut(&mut ImapSession) -> Result<T> + Send + 'static,
    T: Send + 'static,
{
    task::spawn_blocking(move || {
        with_imap(&account, &token, |session| {
            let mut operation = operation
                .lock()
                .map_err(|_| MailError::Other("IMAP operation lock poisoned".to_string()))?;
            operation(session)
        })
    })
    .await
    .map_err(|e| MailError::Other(format!("IMAP task join: {e}")))?
}

/// Run one IMAP operation, refreshing an OAuth token once if authentication fails.
pub async fn run_with_imap_retry<F, T>(
    state: Arc<AppState>,
    account: Account,
    operation: F,
) -> Result<T>
where
    F: FnMut(&mut ImapSession) -> Result<T> + Send + 'static,
    T: Send + 'static,
{
    let operation = Arc::new(Mutex::new(operation));
    let attempt_operation = operation.clone();
    let attempt_account = account.clone();
    run_with_auth_retry(state, account, move |token| {
        let operation = attempt_operation.clone();
        let account = attempt_account.clone();
        async move { run_imap_attempt(account, token, operation).await }
    })
    .await
}

/// Infer the mailbox role from its path (case-insensitive).
pub fn infer_role(path: &str) -> MailboxRole {
    let lower = path.trim().to_ascii_lowercase();
    if lower == "inbox" {
        MailboxRole::Inbox
    } else if lower.contains("sent") {
        MailboxRole::Sent
    } else if lower.contains("draft") {
        MailboxRole::Drafts
    } else if lower == "[gmail]/bin"
        || lower == "[gmail]/trash"
        || lower == "trash"
        || lower == "bin"
        || lower.contains("deleted")
        || lower.contains("trash")
    {
        MailboxRole::Trash
    } else if lower.contains("spam") || lower.contains("junk") {
        MailboxRole::Spam
    } else if lower == "[gmail]/all mail"
        || lower == "all mail"
        || lower == "\\all"
        || lower.contains("archive")
    {
        MailboxRole::Archive
    } else if lower == "all" {
        MailboxRole::All
    } else {
        MailboxRole::Other
    }
}

pub fn is_no_select(attributes: &[imap::types::NameAttribute<'_>]) -> bool {
    attributes.iter().any(|attribute| match attribute {
        imap::types::NameAttribute::NoSelect => true,
        imap::types::NameAttribute::Custom(value) => {
            value.trim().eq_ignore_ascii_case("\\noselect")
        }
        _ => false,
    })
}

pub fn role_from_attributes(
    path: &str,
    attributes: &[imap::types::NameAttribute<'_>],
) -> MailboxRole {
    let mut role = infer_role(path);
    for attribute in attributes {
        let imap::types::NameAttribute::Custom(value) = attribute else {
            continue;
        };
        let special = match value.trim().to_ascii_lowercase().as_str() {
            "\\all" | "\\archive" => Some(MailboxRole::Archive),
            "\\sent" => Some(MailboxRole::Sent),
            "\\drafts" => Some(MailboxRole::Drafts),
            "\\junk" => Some(MailboxRole::Spam),
            "\\trash" => Some(MailboxRole::Trash),
            _ => None,
        };
        if let Some(special) = special {
            role = special;
        }
    }
    role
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

fn header_has_attachment(header_bytes: &[u8]) -> bool {
    let header = String::from_utf8_lossy(header_bytes).to_ascii_lowercase();
    header.contains("multipart/mixed")
        || (header.contains("content-disposition:")
            && (header.contains("attachment") || header.contains("filename")))
}

fn bodystructure_has_attachment(fetch: &imap::types::Fetch) -> bool {
    let Some(structure) = fetch.bodystructure() else {
        return false;
    };
    let structure = format!("{structure:?}").to_ascii_lowercase();
    structure.contains("attachment")
        || structure.contains("filename")
        || (structure.contains("multipart") && structure.contains("mixed"))
}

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
        snippet: String::new(),
        date: parsed.date,
        unread,
        flagged,
        has_attachment: header_has_attachment(header_bytes),
    })
}

fn fetch_snippet(fetch: &imap::types::Fetch) -> String {
    let Some(bytes) = fetch.text() else {
        return String::new();
    };
    let bytes = &bytes[..bytes.len().min(512)];
    let text = String::from_utf8_lossy(bytes);
    let text = mime::html_to_text(&text);
    let clean = text
        .lines()
        .map(str::trim)
        .filter(|line| {
            let lower = line.to_ascii_lowercase();
            !line.is_empty()
                && !line.starts_with("--")
                && !lower.starts_with("content-type:")
                && !lower.starts_with("content-transfer-encoding:")
                && !lower.starts_with("content-disposition:")
                && !lower.starts_with("content-id:")
                && !lower.starts_with("mime-version:")
        })
        .collect::<Vec<_>>()
        .join(" ");
    mime::snippet_with_limit(&clean, "", 160)
}

fn parse_fetch_summary(fetch: &imap::types::Fetch, mailbox: &str) -> Result<MessageSummary> {
    let header = fetch.header().unwrap_or(&[]);
    let mut summary = if header.is_empty() {
        MessageSummary {
            uid: fetch.uid.unwrap_or(0),
            thread_id: String::new(),
            mailbox: mailbox.to_string(),
            from_name: String::new(),
            from_email: String::new(),
            to: String::new(),
            subject: String::new(),
            snippet: String::new(),
            date: String::new(),
            unread: !fetch
                .flags()
                .iter()
                .any(|flag| matches!(flag, imap::types::Flag::Seen)),
            flagged: fetch
                .flags()
                .iter()
                .any(|flag| matches!(flag, imap::types::Flag::Flagged)),
            has_attachment: false,
        }
    } else {
        parse_summary(header, fetch.uid.unwrap_or(0), mailbox, fetch.flags())?
    };
    summary.snippet = fetch_snippet(fetch);
    summary.has_attachment |= bodystructure_has_attachment(fetch);
    Ok(summary)
}

pub fn sort_summaries_newest(summaries: &mut [MessageSummary]) {
    summaries.sort_by(|a, b| {
        let a_date = mime::parse_mail_date_ts(&a.date).unwrap_or(0);
        let b_date = mime::parse_mail_date_ts(&b.date).unwrap_or(0);
        b_date.cmp(&a_date).then_with(|| b.uid.cmp(&a.uid))
    });
}

fn mailbox_status<S: Read + Write>(session: &mut imap::Session<S>, path: &str) -> (u32, u32) {
    let Ok(status) = session.status(path, "(MESSAGES UNSEEN)") else {
        return (0, 0);
    };
    let mut unread = status.unseen.unwrap_or(0);
    let mut total = status.exists;
    while let Ok(response) = session.unsolicited_responses.try_recv() {
        let imap::types::UnsolicitedResponse::Status {
            mailbox,
            attributes,
        } = response
        else {
            continue;
        };
        if mailbox.trim_matches('"') != path.trim_matches('"') {
            continue;
        }
        for attribute in attributes {
            match attribute {
                imap::types::StatusAttribute::Messages(value) => total = value,
                imap::types::StatusAttribute::Unseen(value) => unread = value,
                _ => {}
            }
        }
    }
    (unread, total)
}

pub fn list_mailboxes_in_session<S: Read + Write>(
    session: &mut imap::Session<S>,
) -> Result<Vec<Mailbox>> {
    let names = session
        .list(None, Some("*"))
        .map_err(|e| MailError::Imap(format!("LIST: {e}")))?;
    let mut mailboxes = Vec::new();
    for name in names.iter() {
        let path = name.name().to_string();
        let attributes = name.attributes().to_vec();
        if is_no_select(&attributes) {
            continue;
        }
        let role = role_from_attributes(&path, &attributes);
        let (unread, total) = mailbox_status(session, &path);
        mailboxes.push(Mailbox {
            name: display_name(&path),
            path,
            role,
            unread,
            total,
        });
    }
    Ok(mailboxes)
}

pub async fn list_mailboxes(state: Arc<AppState>, account_id: String) -> Result<Vec<Mailbox>> {
    let account = load_account(&state, &account_id)?;
    let result = run_with_imap_retry(state, account, list_mailboxes_in_session).await;
    match &result {
        Ok(m) => eprintln!("[chibi-mail] list_mailboxes ok: {} mailboxes", m.len()),
        Err(e) => eprintln!("[chibi-mail] list_mailboxes err: {e}"),
    }
    result
}

/// List one page from an existing IMAP session, newest UID page first.
pub fn list_messages_in_session<S: Read + Write>(
    session: &mut imap::Session<S>,
    mailbox: &str,
    limit: u32,
    offset: u32,
) -> Result<Vec<MessageSummary>> {
    session
        .select(mailbox)
        .map_err(|e| MailError::Imap(format!("SELECT {mailbox}: {e}")))?;
    let mut uids: Vec<u32> = session
        .uid_search("ALL")
        .map_err(|e| MailError::Imap(format!("SEARCH ALL: {e}")))?
        .into_iter()
        .collect();
    uids.sort_unstable_by(|a, b| b.cmp(a));
    let uids_slice = uids
        .iter()
        .skip(offset as usize)
        .take(limit as usize)
        .copied()
        .collect::<Vec<_>>();
    if uids_slice.is_empty() {
        return Ok(Vec::new());
    }
    let uid_set = uids_slice
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let fetches = session
        .uid_fetch(
            &uid_set,
            "(UID FLAGS RFC822.HEADER BODYSTRUCTURE BODY.PEEK[TEXT]<0.512>)",
        )
        .map_err(|e| MailError::Imap(format!("FETCH headers: {e}")))?;
    let mut summaries = fetches
        .iter()
        .map(|fetch| parse_fetch_summary(fetch, mailbox))
        .collect::<Result<Vec<_>>>()?;
    sort_summaries_newest(&mut summaries);
    Ok(summaries)
}

pub async fn list_messages(
    state: Arc<AppState>,
    account_id: String,
    mailbox: String,
    limit: u32,
    offset: u32,
) -> Result<Vec<MessageSummary>> {
    let account = load_account(&state, &account_id)?;
    run_with_imap_retry(state, account, move |session| {
        list_messages_in_session(session, &mailbox, limit, offset)
    })
    .await
}

pub fn fetch_message_in_session<S: Read + Write>(
    session: &mut imap::Session<S>,
    mailbox: &str,
    uid: u32,
) -> Result<Message> {
    session
        .select(mailbox)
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
        mailbox: mailbox.to_string(),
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
}

pub async fn fetch_message(
    state: Arc<AppState>,
    account_id: String,
    mailbox: String,
    uid: u32,
) -> Result<Message> {
    let account = load_account(&state, &account_id)?;
    run_with_imap_retry(state, account, move |session| {
        fetch_message_in_session(session, &mailbox, uid)
    })
    .await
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
    let flag_str = match flag {
        "Seen" => "\\Seen",
        "Flagged" => "\\Flagged",
        _ => return Err(MailError::Imap(format!("unknown flag: {flag}"))),
    };
    let account = load_account(&state, &account_id)?;
    let op = if value { "+" } else { "-" };
    let query = format!("{op}FLAGS.SILENT {flag_str}");
    let uid_str = uid.to_string();
    let flag_owned = flag.to_string();
    run_with_imap_retry(state, account, move |session| {
        session
            .select(&mailbox)
            .map_err(|e| MailError::Imap(format!("SELECT {mailbox}: {e}")))?;
        session
            .uid_store(&uid_str, &query)
            .map_err(|e| MailError::Imap(format!("STORE {uid} {flag_owned}: {e}")))?;
        Ok(())
    })
    .await
}

pub fn move_message_in_session<S: Read + Write>(
    session: &mut imap::Session<S>,
    from: &str,
    to: &str,
    uid: u32,
) -> Result<()> {
    session
        .select(from)
        .map_err(|e| MailError::Imap(format!("SELECT {from}: {e}")))?;
    let uid = uid.to_string();
    session
        .uid_copy(&uid, to)
        .map_err(|e| MailError::Imap(format!("COPY {uid} to {to}: {e}")))?;
    session
        .uid_store(&uid, "+FLAGS.SILENT \\Deleted")
        .map_err(|e| MailError::Imap(format!("STORE {uid} +Deleted: {e}")))?;
    session
        .expunge()
        .map_err(|e| MailError::Imap(format!("EXPUNGE: {e}")))?;
    Ok(())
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
    if from.eq_ignore_ascii_case(&to) {
        return Ok(());
    }
    let account = load_account(&state, &account_id)?;
    let imap_from = from.clone();
    let imap_to = to.clone();
    let db_state = state.clone();
    run_with_imap_retry(state, account, move |session| {
        move_message_in_session(session, &imap_from, &imap_to, uid)
    })
    .await?;
    delete_moved_source(&db_state, &account_id, &from, uid)
}

fn delete_moved_source(state: &AppState, account_id: &str, from: &str, uid: u32) -> Result<()> {
    let connection = state
        .db
        .lock()
        .map_err(|e| MailError::Db(format!("move cache lock: {e}")))?;
    connection.delete_message(account_id, from, uid)
}

async fn run_plain_attempt<F>(
    account: Account,
    token: String,
    operation: Arc<Mutex<F>>,
) -> Result<()>
where
    F: FnMut(&mut imap::Session<TcpStream>) -> Result<()> + Send + 'static,
{
    task::spawn_blocking(move || {
        with_plain_imap(&account, &token, |session| {
            let mut operation = operation
                .lock()
                .map_err(|_| MailError::Other("IMAP operation lock poisoned".to_string()))?;
            operation(session)
        })
    })
    .await
    .map_err(|e| MailError::Other(format!("IMAP task join: {e}")))?
}

pub async fn move_message_with_plain_tcp(
    state: Arc<AppState>,
    account_id: String,
    uid: u32,
    from: String,
    to: String,
) -> Result<()> {
    if from.eq_ignore_ascii_case(&to) {
        return Ok(());
    }
    let account = load_account(&state, &account_id)?;
    let imap_from = from.clone();
    let imap_to = to.clone();
    let operation = Arc::new(Mutex::new(move |session: &mut imap::Session<TcpStream>| {
        move_message_in_session(session, &imap_from, &imap_to, uid)
    }));
    let attempt_operation = operation.clone();
    let attempt_account = account.clone();
    let db_state = state.clone();
    run_with_auth_retry(state, account, move |token| {
        let operation = attempt_operation.clone();
        let account = attempt_account.clone();
        async move { run_plain_attempt(account, token, operation).await }
    })
    .await?;
    delete_moved_source(&db_state, &account_id, &from, uid)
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
    let uid_str = uid.to_string();
    run_with_imap_retry(state, account, move |session| {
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
    .await
}

pub fn build_imap_search_query(query: &str) -> String {
    let expression = query
        .split_whitespace()
        .map(|token| {
            let escaped = token.replace('\\', "\\\\").replace('"', "\\\"");
            format!("TEXT \"{escaped}\"")
        })
        .collect::<Vec<_>>()
        .join(" ");
    if expression.is_empty() {
        "ALL".to_string()
    } else {
        expression
    }
}

fn search_expression_in_session<S: Read + Write>(
    session: &mut imap::Session<S>,
    mailbox: &str,
    expression: &str,
    limit: u32,
) -> Result<Vec<MessageSummary>> {
    session
        .select(mailbox)
        .map_err(|e| MailError::Imap(format!("SELECT {mailbox}: {e}")))?;
    let mut uids: Vec<u32> = session
        .uid_search(expression)
        .map_err(|e| MailError::Imap(format!("SEARCH {expression}: {e}")))?
        .into_iter()
        .collect();
    uids.sort_unstable_by(|a, b| b.cmp(a));
    uids.truncate(limit as usize);
    if uids.is_empty() {
        return Ok(Vec::new());
    }
    let uid_set = uids
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let fetches = session
        .uid_fetch(
            &uid_set,
            "(UID FLAGS RFC822.HEADER BODYSTRUCTURE BODY.PEEK[TEXT]<0.512>)",
        )
        .map_err(|e| MailError::Imap(format!("FETCH headers: {e}")))?;
    let mut summaries = fetches
        .iter()
        .map(|fetch| parse_fetch_summary(fetch, mailbox))
        .collect::<Result<Vec<_>>>()?;
    sort_summaries_newest(&mut summaries);
    Ok(summaries)
}

pub fn search_in_session<S: Read + Write>(
    session: &mut imap::Session<S>,
    mailbox: &str,
    query: &str,
) -> Result<Vec<MessageSummary>> {
    let expression = build_imap_search_query(query);
    search_expression_in_session(session, mailbox, &expression, 50)
}

pub async fn search_expression(
    state: Arc<AppState>,
    account_id: String,
    mailbox: String,
    expression: String,
    limit: u32,
) -> Result<Vec<MessageSummary>> {
    let account = load_account(&state, &account_id)?;
    run_with_imap_retry(state, account, move |session| {
        search_expression_in_session(session, &mailbox, &expression, limit)
    })
    .await
}

pub trait IntoMailbox {
    fn into_mailbox(self) -> Option<String>;
}

impl IntoMailbox for String {
    fn into_mailbox(self) -> Option<String> {
        Some(self)
    }
}

impl IntoMailbox for &str {
    fn into_mailbox(self) -> Option<String> {
        Some(self.to_string())
    }
}

impl IntoMailbox for &String {
    fn into_mailbox(self) -> Option<String> {
        Some(self.clone())
    }
}

impl IntoMailbox for Option<String> {
    fn into_mailbox(self) -> Option<String> {
        self
    }
}

impl IntoMailbox for Option<&str> {
    fn into_mailbox(self) -> Option<String> {
        self.map(str::to_string)
    }
}

pub async fn search_mailbox<M, Q>(
    state: Arc<AppState>,
    account_id: String,
    mailbox: M,
    query: Q,
) -> Result<Vec<MessageSummary>>
where
    M: IntoMailbox + Send,
    Q: Into<String> + Send,
{
    let expression = build_imap_search_query(&query.into());
    let mailbox = mailbox
        .into_mailbox()
        .unwrap_or_else(|| "INBOX".to_string());
    let mailbox = if mailbox.is_empty() {
        "INBOX".to_string()
    } else {
        mailbox
    };
    search_expression(state, account_id, mailbox, expression, 50).await
}

pub async fn search(
    state: Arc<AppState>,
    account_id: String,
    query: String,
) -> Result<Vec<MessageSummary>> {
    search_mailbox(state, account_id, "INBOX", query).await
}

pub fn deduplicate_summaries(summaries: Vec<MessageSummary>) -> Vec<MessageSummary> {
    let mut seen = std::collections::HashSet::new();
    summaries
        .into_iter()
        .filter(|summary| {
            let id = summary.thread_id.trim();
            let key = if id.starts_with('<') && id.ends_with('>') {
                format!("id:{id}")
            } else {
                format!(
                    "tuple:{}\0{}\0{}",
                    summary.from_email, summary.subject, summary.date
                )
            };
            seen.insert(key)
        })
        .collect()
}

pub async fn search_starred(
    state: Arc<AppState>,
    account_id: String,
    mailboxes: Vec<Mailbox>,
    limit: u32,
) -> Result<Vec<MessageSummary>> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    let mut summaries = Vec::new();
    for mailbox in mailboxes {
        if matches!(mailbox.role, MailboxRole::Trash | MailboxRole::Spam) {
            continue;
        }
        let messages = search_expression(
            state.clone(),
            account_id.clone(),
            mailbox.path,
            "FLAGGED".to_string(),
            limit,
        )
        .await?;
        summaries.extend(messages);
    }
    sort_summaries_newest(&mut summaries);
    Ok(deduplicate_summaries(summaries)
        .into_iter()
        .take(limit as usize)
        .collect())
}

/// Sync recent mail for an account.
///
/// For v1, this is a simple validation: connect, auth, select INBOX, noop.
/// Future versions can cache messages in the local database.
#[allow(dead_code)]
pub async fn sync(state: Arc<AppState>, account_id: String) -> Result<()> {
    let account = load_account(&state, &account_id)?;
    run_with_imap_retry(state, account, |session| {
        session
            .select("INBOX")
            .map_err(|e| MailError::Imap(format!("SELECT INBOX: {e}")))?;
        session
            .noop()
            .map_err(|e| MailError::Imap(format!("NOOP: {e}")))?;
        Ok(())
    })
    .await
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
        assert_eq!(infer_role("[Gmail]/All Mail"), MailboxRole::Archive);
        assert_eq!(infer_role("[Gmail]/Sent Mail"), MailboxRole::Sent);
        assert_eq!(infer_role("INBOX"), MailboxRole::Inbox);
    }
}
