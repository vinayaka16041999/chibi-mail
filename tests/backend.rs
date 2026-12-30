use std::cell::RefCell;
use std::future::Future;
use std::io::{BufRead, BufReader, Cursor, Read, Write};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use chibi_mail::mail::{accounts, imap, mime, smtp};
use chibi_mail::state::{AppState, UiEvent};
use chibi_mail::types::{
    Account, Attachment, AuthKind, Draft, MailboxRole, Message, MessageSummary, Provider,
};
use chrono::{DateTime, Utc};
use rusqlite::Connection;

static NEXT_ID: AtomicUsize = AtomicUsize::new(0);

struct TestState {
    state: Option<Arc<AppState>>,
    _receiver: Option<std::sync::mpsc::Receiver<UiEvent>>,
    root: PathBuf,
    db_path: PathBuf,
}

impl TestState {
    fn build(name: &str, legacy_sql: Option<&str>) -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "chibi-mail-backend-{name}-{}-{nonce}-{id}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let db_path = root.join("chibi-mail.db");
        if let Some(sql) = legacy_sql {
            Connection::open(&db_path)
                .unwrap()
                .execute_batch(sql)
                .unwrap();
        }
        let (state, receiver) =
            AppState::bootstrap_live(root.join("config.json"), db_path.clone()).unwrap();
        Self {
            state: Some(state),
            _receiver: Some(receiver),
            root,
            db_path,
        }
    }

    fn new(name: &str) -> Self {
        Self::build(name, None)
    }

    fn with_sql(name: &str, sql: &str) -> Self {
        Self::build(name, Some(sql))
    }

    fn state(&self) -> Arc<AppState> {
        self.state.as_ref().unwrap().clone()
    }
}

impl Drop for TestState {
    fn drop(&mut self) {
        self.state.take();
        self._receiver.take();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn account() -> Account {
    Account {
        id: "account-1".to_string(),
        email: "user@example.test".to_string(),
        display_name: "Test User".to_string(),
        provider: Provider::Gmail,
        imap_host: "127.0.0.1".to_string(),
        imap_port: 1,
        smtp_host: "127.0.0.1".to_string(),
        smtp_port: 1,
        auth: AuthKind::Password,
        access_token: None,
        refresh_token: None,
        token_expiry: 0,
        password: Some("secret".to_string()),
        signature: String::new(),
    }
}

fn install_account(test: &TestState) {
    accounts::add(&test.state(), account()).unwrap();
}

fn summary(uid: u32, mailbox: &str, date: &str) -> MessageSummary {
    MessageSummary {
        uid,
        thread_id: format!("<message-{uid}@example.test>"),
        mailbox: mailbox.to_string(),
        from_name: "Sender".to_string(),
        from_email: "sender@example.test".to_string(),
        to: "user@example.test".to_string(),
        subject: format!("Message {uid}"),
        snippet: String::new(),
        date: date.to_string(),
        unread: true,
        flagged: true,
        has_attachment: false,
    }
}

fn full_message() -> Message {
    Message {
        uid: 1,
        thread_id: "<message-1@example.test>".to_string(),
        mailbox: "INBOX".to_string(),
        from_name: "Sender".to_string(),
        from_email: "sender@example.test".to_string(),
        to: "user@example.test".to_string(),
        cc: "copy@example.test".to_string(),
        subject: "Subject".to_string(),
        date: "Sun, 27 Dec 2026 07:00:00 +0000".to_string(),
        message_id: "<message-1@example.test>".to_string(),
        in_reply_to: "<root@example.test>".to_string(),
        references: vec!["<root@example.test>".to_string()],
        body_text: "body".to_string(),
        body_html: "<p>body</p>".to_string(),
        attachments: vec![Attachment {
            part_id: "part-1".to_string(),
            filename: "note.txt".to_string(),
            mime: "text/plain".to_string(),
            size: 4,
            data: Some(b"data".to_vec()),
        }],
        unread: true,
        flagged: true,
    }
}

fn run<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

#[test]
fn legacy_dates_backfill_and_sort_chronologically() {
    let test = TestState::with_sql(
        "dates",
        r#"
        CREATE TABLE messages (
            account_id TEXT NOT NULL, mailbox TEXT NOT NULL, uid INTEGER NOT NULL,
            thread_id TEXT NOT NULL DEFAULT '', from_name TEXT NOT NULL DEFAULT '',
            from_email TEXT NOT NULL DEFAULT '', "to" TEXT NOT NULL DEFAULT '',
            subject TEXT NOT NULL DEFAULT '', snippet TEXT NOT NULL DEFAULT '',
            date TEXT NOT NULL DEFAULT '', unread INTEGER NOT NULL DEFAULT 0,
            flagged INTEGER NOT NULL DEFAULT 0, has_attachment INTEGER NOT NULL DEFAULT 0,
            body_text TEXT, body_html TEXT, message_id TEXT,
            PRIMARY KEY(account_id, mailbox, uid)
        );
        INSERT INTO messages (account_id, mailbox, uid, subject, date)
        VALUES ('account-1', 'INBOX', 7, 'seven', 'Sun, 27 Dec 2026 07:00:00 +0000');
        INSERT INTO messages (account_id, mailbox, uid, subject, date)
        VALUES ('account-1', 'INBOX', 9, 'nine', 'Sun, 27 Dec 2026 07:00:00 +0000');
        INSERT INTO messages (account_id, mailbox, uid, subject, date)
        VALUES ('account-1', 'INBOX', 11, 'unknown', 'not-a-date');
        "#,
    );
    let state = test.state();
    let listed = state
        .db
        .lock()
        .unwrap()
        .list_folder_summaries("account-1", &["INBOX".to_string()], 10)
        .unwrap();
    assert_eq!(
        listed.iter().map(|message| message.uid).collect::<Vec<_>>(),
        vec![9, 7, 11]
    );
    let connection = Connection::open(&test.db_path).unwrap();
    let date_ts: i64 = connection
        .query_row("SELECT date_ts FROM messages WHERE uid = 7", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(
        date_ts,
        mime::parse_mail_date_ts("Sun, 27 Dec 2026 07:00:00 +0000").unwrap()
    );
    assert_eq!(mime::parse_mail_date_ts("not-a-date"), None);
    assert_eq!(
        chibi_mail::mail_backend::parse_date("not-a-date"),
        DateTime::<Utc>::UNIX_EPOCH
    );
}

#[test]
fn summary_upsert_does_not_clobber_full_message_fields() {
    let test = TestState::new("upsert");
    install_account(&test);
    let state = test.state();
    let message = full_message();
    state
        .db
        .lock()
        .unwrap()
        .upsert_full_message("account-1", &message)
        .unwrap();
    let mut update = summary(1, "INBOX", "Sun, 27 Dec 2026 07:00:00 +0000");
    update.snippet = "replacement".to_string();
    update.has_attachment = false;
    state
        .db
        .lock()
        .unwrap()
        .upsert_message("account-1", &update, None, None)
        .unwrap();
    let stored = state
        .db
        .lock()
        .unwrap()
        .get_message("account-1", "INBOX", 1)
        .unwrap()
        .unwrap();
    assert_eq!(stored.body_text, "body");
    assert_eq!(stored.body_html, "<p>body</p>");
    assert_eq!(stored.cc, "copy@example.test");
    assert_eq!(stored.in_reply_to, "<root@example.test>");
    assert_eq!(stored.references, vec!["<root@example.test>"]);
    assert_eq!(
        stored.attachments[0].data.as_deref(),
        Some(b"data".as_slice())
    );
    let listed = state
        .db
        .lock()
        .unwrap()
        .list_messages("account-1", "INBOX", 10, 0)
        .unwrap();
    assert_eq!(listed[0].snippet, "body");
    assert!(listed[0].has_attachment);
}

#[test]
fn legacy_attachments_and_blob_round_trip() {
    let test = TestState::with_sql(
        "attachments",
        r#"
        CREATE TABLE attachments (
            account_id TEXT NOT NULL, mailbox TEXT NOT NULL, uid INTEGER NOT NULL,
            part_id TEXT NOT NULL, filename TEXT NOT NULL DEFAULT '',
            mime TEXT NOT NULL DEFAULT '', size INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY(account_id, mailbox, uid, part_id)
        );
        "#,
    );
    install_account(&test);
    let state = test.state();
    state
        .db
        .lock()
        .unwrap()
        .upsert_full_message("account-1", &full_message())
        .unwrap();
    let stored = state
        .db
        .lock()
        .unwrap()
        .get_message("account-1", "INBOX", 1)
        .unwrap()
        .unwrap();
    assert_eq!(stored.attachments.len(), 1);
    assert_eq!(
        stored.attachments[0].data.as_deref(),
        Some(b"data".as_slice())
    );
    let connection = Connection::open(&test.db_path).unwrap();
    let mut statement = connection
        .prepare("PRAGMA table_info(attachments)")
        .unwrap();
    let columns = statement
        .query_map([], |row| row.get::<_, String>(1))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    assert!(columns.iter().any(|column| column == "data"));
}

#[test]
fn mime_attachment_bytes_cover_text_html_and_binary() {
    let text = mail_parser::PartType::Text("txt".into());
    let html = mail_parser::PartType::Html("<b>html</b>".into());
    let binary = mail_parser::PartType::Binary(b"bin".as_slice().into());
    assert_eq!(mime::attachment_bytes(&text), b"txt");
    assert_eq!(mime::attachment_bytes(&html), b"<b>html</b>");
    assert_eq!(mime::attachment_bytes(&binary), b"bin");
}

#[test]
fn starred_cache_deduplicates_folders_and_excludes_trash_spam() {
    let test = TestState::new("starred");
    install_account(&test);
    let state = test.state();
    let date = "Sun, 27 Dec 2026 07:00:00 +0000";
    let first = summary(1, "INBOX", date);
    let mut duplicate = summary(2, "[Gmail]/All Mail", date);
    duplicate.subject = first.subject.clone();
    duplicate.thread_id = first.thread_id.clone();
    let trash = summary(3, "Trash", date);
    let spam = summary(4, "Spam", date);
    {
        let db = state.db.lock().unwrap();
        for message in [&first, &duplicate, &trash, &spam] {
            db.upsert_message("account-1", message, None, None).unwrap();
        }
    }
    let starred = state
        .db
        .lock()
        .unwrap()
        .list_starred("account-1", 100)
        .unwrap();
    assert_eq!(starred.len(), 1);
    assert!(!starred[0].mailbox.eq_ignore_ascii_case("Trash"));
    assert!(!starred[0].mailbox.eq_ignore_ascii_case("Spam"));

    let mut other = summary(5, "INBOX", date);
    other.thread_id = "not-an-id".to_string();
    other.subject = first.subject.clone();
    let mut fallback_duplicate = summary(6, "[Gmail]/All Mail", date);
    fallback_duplicate.thread_id = "another-thread".to_string();
    fallback_duplicate.subject = first.subject.clone();
    let deduplicated = chibi_mail::mail_backend::deduplicate_summaries(vec![
        first.clone(),
        duplicate,
        other,
        fallback_duplicate,
    ]);
    assert_eq!(deduplicated.len(), 2);
}

#[test]
fn archive_roles_and_noselect_attributes_are_recognized() {
    assert_eq!(imap::infer_role("[Gmail]/All Mail"), MailboxRole::Archive);
    assert_eq!(imap::infer_role("\\All"), MailboxRole::Archive);
    let all = [::imap::types::NameAttribute::Custom("\\All".into())];
    assert_eq!(
        imap::role_from_attributes("INBOX", &all),
        MailboxRole::Archive
    );
    assert!(imap::is_no_select(&[
        ::imap::types::NameAttribute::NoSelect
    ]));
    assert!(imap::is_no_select(&[::imap::types::NameAttribute::Custom(
        "\\noselect".into()
    )]));
    assert!(chibi_mail::mail_backend::includes_folder(
        MailboxRole::All,
        chibi_mail::workspace::Folder::Archive
    ));
    assert!(chibi_mail::mail_backend::includes_folder(
        MailboxRole::Archive,
        chibi_mail::workspace::Folder::Archive
    ));
}

#[test]
fn self_move_is_a_noop_and_preserves_the_cached_source() {
    let test = TestState::new("self-move");
    install_account(&test);
    let state = test.state();
    let message = summary(1, "INBOX", "Sun, 27 Dec 2026 07:00:00 +0000");
    state
        .db
        .lock()
        .unwrap()
        .upsert_message("account-1", &message, None, None)
        .unwrap();
    let task_state = state.clone();
    state
        .runtime
        .block_on(imap::move_message(
            task_state,
            "account-1".to_string(),
            1,
            "INBOX".to_string(),
            "inbox".to_string(),
        ))
        .unwrap();
    assert!(state
        .db
        .lock()
        .unwrap()
        .get_message("account-1", "INBOX", 1)
        .unwrap()
        .is_some());
}

#[test]
fn imap_search_queries_are_quoted_and_empty_means_all() {
    assert_eq!(imap::build_imap_search_query(""), "ALL");
    assert_eq!(imap::build_imap_search_query("  \t "), "ALL");
    assert_eq!(
        imap::build_imap_search_query("hello world"),
        "TEXT \"hello\" TEXT \"world\""
    );
    assert_eq!(
        imap::build_imap_search_query("a\"b\\c"),
        "TEXT \"a\\\"b\\\\c\""
    );
}

#[test]
fn recipient_parser_and_rfc_headers_are_preserved() {
    let parsed =
        smtp::parse_address_list("\"Bob, Jr\" <bob@example.test>; carol@example.test").unwrap();
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].name.as_deref(), Some("Bob, Jr"));
    assert!(smtp::parse_address_list("bob@example.test, not-an-email").is_err());
    let message = mime::parse(
        b"From: Alice <alice@example.test>\r\n\
          To: Bob <bob@example.test>\r\n\
          Cc: Carol <carol@example.test>\r\n\
          Bcc: Hidden <hidden@example.test>\r\n\
          In-Reply-To: <original@example.test>\r\n\
          References: <root@example.test> <middle@example.test>\r\n\r\nBody",
    )
    .unwrap();
    assert!(message.cc.contains("carol@example.test"));
    assert_eq!(message.in_reply_to, "original@example.test");
    assert_eq!(
        message.references,
        vec!["root@example.test", "middle@example.test"]
    );
}

#[test]
fn draft_upsert_updates_in_place_and_delete_removes_it() {
    let test = TestState::new("drafts");
    let state = test.state();
    let mut draft = Draft {
        id: "draft-1".to_string(),
        account_id: "account-1".to_string(),
        to: "bob@example.test".to_string(),
        subject: "first".to_string(),
        ..Draft::default()
    };
    state.db.lock().unwrap().save_draft(&draft).unwrap();
    draft.subject = "updated".to_string();
    state.db.lock().unwrap().save_draft(&draft).unwrap();
    let drafts = state.db.lock().unwrap().list_drafts("account-1").unwrap();
    assert_eq!(drafts.len(), 1);
    assert_eq!(drafts[0].subject, "updated");
    state.db.lock().unwrap().delete_draft("draft-1").unwrap();
    assert!(state
        .db
        .lock()
        .unwrap()
        .list_drafts("account-1")
        .unwrap()
        .is_empty());
}

#[test]
fn authentication_retry_refreshes_once_and_skips_other_errors() {
    let attempts = Arc::new(AtomicUsize::new(0));
    let operation_attempts = attempts.clone();
    let result: Result<u32, chibi_mail::error::MailError> = run(imap::run_with_retry(
        true,
        || std::future::ready(Ok("old-token".to_string())),
        || std::future::ready(Ok("new-token".to_string())),
        move |token| {
            operation_attempts.fetch_add(1, Ordering::SeqCst);
            let result = if token == "old-token" {
                Err(chibi_mail::error::MailError::Imap(
                    "XOAUTH2: authentication failed".to_string(),
                ))
            } else {
                assert_eq!(token, "new-token");
                Ok(42)
            };
            std::future::ready(result)
        },
    ));
    assert_eq!(result.unwrap(), 42);
    assert_eq!(attempts.load(Ordering::SeqCst), 2);

    let attempts = Arc::new(AtomicUsize::new(0));
    let operation_attempts = attempts.clone();
    let result: Result<(), chibi_mail::error::MailError> = run(imap::run_with_retry(
        true,
        || std::future::ready(Ok("token".to_string())),
        || std::future::ready(Ok("refreshed".to_string())),
        move |_| {
            operation_attempts.fetch_add(1, Ordering::SeqCst);
            std::future::ready(Err(chibi_mail::error::MailError::Imap(
                "SELECT failed".to_string(),
            )))
        },
    ));
    assert!(result.is_err());
    assert_eq!(attempts.load(Ordering::SeqCst), 1);
}

#[test]
fn send_results_delete_only_successful_drafts() {
    let test = TestState::new("send-results");
    install_account(&test);
    let state = test.state();
    let make_draft = |id: &str| Draft {
        id: id.to_string(),
        account_id: "account-1".to_string(),
        to: "bob@example.test".to_string(),
        ..Draft::default()
    };
    state
        .db
        .lock()
        .unwrap()
        .save_draft(&make_draft("sent"))
        .unwrap();
    state
        .db
        .lock()
        .unwrap()
        .save_draft(&make_draft("retained"))
        .unwrap();
    chibi_mail::mail_backend::complete_send_draft(&state, "sent".to_string(), Ok(()));
    chibi_mail::mail_backend::complete_send_draft(
        &state,
        "retained".to_string(),
        Err("smtp unavailable".to_string()),
    );
    let remaining = state.db.lock().unwrap().list_drafts("account-1").unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].id, "retained");
    assert_eq!(state.take_cleared_drafts(), vec!["sent".to_string()]);
    let events = test
        ._receiver
        .as_ref()
        .unwrap()
        .try_iter()
        .collect::<Vec<_>>();
    assert!(events
        .iter()
        .any(|event| matches!(event, UiEvent::SendOk(Some(id)) if id == "sent")));
    assert!(events
        .iter()
        .any(|event| matches!(event, UiEvent::SendErr(_))));
}

#[derive(Debug)]
struct ScriptedStream {
    response: Cursor<Vec<u8>>,
    written: Rc<RefCell<Vec<u8>>>,
}

impl ScriptedStream {
    fn new(response: &[u8]) -> Self {
        Self {
            response: Cursor::new(response.to_vec()),
            written: Rc::new(RefCell::new(Vec::new())),
        }
    }
}

impl Read for ScriptedStream {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.response.read(buffer)
    }
}

impl Write for ScriptedStream {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        self.written.borrow_mut().extend_from_slice(buffer);
        Ok(buffer.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn scripted_session(script: &[u8]) -> (::imap::Session<ScriptedStream>, Rc<RefCell<Vec<u8>>>) {
    let stream = ScriptedStream::new(script);
    let written = stream.written.clone();
    let mut client = ::imap::Client::new(stream);
    client.read_greeting().unwrap();
    let session = match client.login("user", "password") {
        Ok(session) => session,
        Err((error, _)) => panic!("IMAP login failed: {error}"),
    };
    (session, written)
}

#[test]
fn scripted_mailbox_listing_skips_noselect_and_uses_special_use() {
    let script = b"* OK ready\r\n\
        a1 OK Logged in\r\n\
        * LIST (\\Noselect) \"/\" \"[Gmail]\"\r\n\
        * LIST (\\HasNoChildren \\All) \"/\" \"[Gmail]/All Mail\"\r\n\
        * LIST (\\HasNoChildren) \"/\" \"INBOX\"\r\n\
        a2 OK LIST done\r\n\
        * STATUS \"[Gmail]/All Mail\" (MESSAGES 4 UNSEEN 2)\r\n\
        a3 OK STATUS done\r\n\
        * STATUS INBOX (MESSAGES 3 UNSEEN 1)\r\n\
        a4 OK STATUS done\r\n\
        a5 OK LOGOUT done\r\n";
    let (mut session, commands) = scripted_session(script);
    let mailboxes = imap::list_mailboxes_in_session(&mut session).unwrap();
    let _ = session.logout();
    assert_eq!(mailboxes.len(), 2);
    assert!(mailboxes.iter().all(|mailbox| mailbox.path != "[Gmail]"));
    let all_mail = mailboxes
        .iter()
        .find(|mailbox| mailbox.path == "[Gmail]/All Mail")
        .unwrap();
    assert_eq!(all_mail.role, MailboxRole::Archive);
    assert_eq!(all_mail.unread, 2);
    assert_eq!(all_mail.total, 4);
    drop(session);
    let commands = String::from_utf8(commands.borrow().clone()).unwrap();
    assert_eq!(commands.matches("STATUS").count(), 2, "{commands}");
    assert!(!commands.contains("STATUS [Gmail]"));
    assert!(!commands.contains("STATUS \"[Gmail]\""));
}

#[test]
fn scripted_imap_list_messages_parses_bounded_snippet() {
    let header = b"From: Sender <sender@example.test>\r\nTo: user@example.test\r\nSubject: bounded preview\r\nDate: Sun, 27 Dec 2026 07:00:00 +0000\r\nMessage-ID: <preview@example.test>\r\nContent-Type: text/plain\r\n\r\n";
    let preview = b"Hello from the bounded preview.";
    let mut script = b"* OK ready\r\n\
        a1 OK Logged in\r\n\
        * 1 EXISTS\r\n\
        * 1 RECENT\r\n\
        * OK [UIDVALIDITY 1] UIDs valid\r\n\
        * OK [UIDNEXT 8] Predicted next UID\r\n\
        a2 OK [READ-WRITE] Select completed\r\n\
        * SEARCH 7\r\n\
        a3 OK Search completed\r\n"
        .to_vec();
    script.extend_from_slice(
        format!(
            "* 1 FETCH (UID 7 FLAGS (\\Seen) RFC822.HEADER {{{}}}\r\n",
            header.len()
        )
        .as_bytes(),
    );
    script.extend_from_slice(header);
    script.extend_from_slice(
        b" BODYSTRUCTURE (\"TEXT\" \"PLAIN\" (\"CHARSET\" \"iso-8859-1\") NIL NIL \"QUOTED-PRINTABLE\" 1315 42 NIL NIL NIL NIL)",
    );
    script.extend_from_slice(format!(" BODY[TEXT]<0> {{{}}}\r\n", preview.len()).as_bytes());
    script.extend_from_slice(preview);
    script.extend_from_slice(b")\r\na4 OK FETCH completed\r\na5 OK LOGOUT done\r\n");

    let (mut session, _commands) = scripted_session(&script);
    let messages = imap::list_messages_in_session(&mut session, "INBOX", 10, 0).unwrap();
    let _ = session.logout();
    drop(session);

    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].snippet, "Hello from the bounded preview.");
}

fn push_fetch(script: &mut Vec<u8>, sequence: u32, uid: u32, flags: &str, header: &[u8]) {
    script.extend_from_slice(
        format!(
            "* {sequence} FETCH (UID {uid} FLAGS ({flags}) RFC822.HEADER {{{}}}\r\n",
            header.len()
        )
        .as_bytes(),
    );
    script.extend_from_slice(header);
    script.extend_from_slice(b")\r\n");
}

#[test]
fn paged_messages_are_sorted_by_date_and_uid() {
    let mut script = b"* OK ready\r\na1 OK Logged in\r\n".to_vec();
    script.extend_from_slice(
        b"* 2 EXISTS\r\n\
          * 1 RECENT\r\n\
          * OK [UIDVALIDITY 1] UIDs valid\r\n\
          * OK [UIDNEXT 3] Predicted next UID\r\n\
          a2 OK [READ-WRITE] Select completed\r\n",
    );
    script.extend_from_slice(b"* SEARCH 1 3 2\r\na3 OK Search completed\r\n");
    let older = b"From: Sender <sender@example.test>\r\nTo: user@example.test\r\nSubject: older\r\nDate: Sun, 27 Dec 2026 07:00:00 +0000\r\nMessage-ID: <2@example.test>\r\nContent-Type: text/plain\r\n\r\n";
    let newer = b"From: Sender <sender@example.test>\r\nTo: user@example.test\r\nSubject: newer\r\nDate: Mon, 28 Dec 2026 07:00:00 +0000\r\nMessage-ID: <1@example.test>\r\nContent-Type: text/plain\r\nContent-Disposition: attachment; filename=\"x.txt\"\r\n\r\n";
    push_fetch(&mut script, 1, 2, "\\Seen", older);
    push_fetch(&mut script, 2, 1, "", newer);
    script.extend_from_slice(b"a4 OK FETCH completed\r\na5 OK LOGOUT done\r\n");
    let (mut session, commands) = scripted_session(&script);
    let messages = imap::list_messages_in_session(&mut session, "INBOX", 2, 1).unwrap();
    let _ = session.logout();
    drop(session);
    assert_eq!(
        messages
            .iter()
            .map(|message| message.uid)
            .collect::<Vec<_>>(),
        vec![1, 2]
    );
    assert!(messages[0].has_attachment);
    assert!(!messages[1].has_attachment);
    let commands = String::from_utf8(commands.borrow().clone()).unwrap();
    assert!(commands.contains("UID FETCH 2,1"), "{commands}");
    assert!(commands.contains("BODYSTRUCTURE"), "{commands}");
    assert!(!commands.contains("UID FETCH 3"));
}

fn spawn_move_server() -> (u16, std::thread::JoinHandle<()>) {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(10)))
            .unwrap();
        stream.write_all(b"* OK ready\r\n").unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                break;
            }
            let tag = line.split_whitespace().next().unwrap_or("").to_string();
            let upper = line.to_ascii_uppercase();
            let response = if upper.contains(" LOGIN ") {
                format!("{tag} OK Logged in\r\n")
            } else if upper.contains(" SELECT ") {
                format!(
                    "* 1 EXISTS\r\n* 1 RECENT\r\n* OK [UIDVALIDITY 1] UIDs valid\r\n* OK [UIDNEXT 2] Predicted next UID\r\n{tag} OK [READ-WRITE] Select completed\r\n"
                )
            } else if upper.contains(" UID COPY ") {
                format!("{tag} OK COPY completed\r\n")
            } else if upper.contains(" UID STORE ") {
                format!("{tag} OK STORE completed\r\n")
            } else if upper.contains(" EXPUNGE") {
                format!("{tag} OK EXPUNGE completed\r\n")
            } else if upper.contains(" LOGOUT") {
                format!("{tag} OK LOGOUT completed\r\n")
            } else {
                format!("{tag} BAD unsupported\r\n")
            };
            stream.write_all(response.as_bytes()).unwrap();
            stream.flush().unwrap();
            if upper.contains(" LOGOUT") {
                break;
            }
        }
    });
    (port, handle)
}

#[test]
fn successful_move_deletes_the_cached_source_row() {
    let (port, server) = spawn_move_server();
    let test = TestState::new("move");
    let mut account = account();
    account.imap_port = port;
    accounts::add(&test.state(), account).unwrap();
    let state = test.state();
    let message = summary(1, "INBOX", "Sun, 27 Dec 2026 07:00:00 +0000");
    state
        .db
        .lock()
        .unwrap()
        .upsert_message("account-1", &message, None, None)
        .unwrap();
    let task_state = state.clone();
    let result = state.runtime.block_on(imap::move_message_with_plain_tcp(
        task_state,
        "account-1".to_string(),
        1,
        "INBOX".to_string(),
        "Archive".to_string(),
    ));
    server.join().unwrap();
    result.unwrap();
    assert!(state
        .db
        .lock()
        .unwrap()
        .get_message("account-1", "INBOX", 1)
        .unwrap()
        .is_none());
}

#[test]
fn retry_refreshes_then_uses_a_scripted_imap_transport() {
    let attempts = Arc::new(AtomicUsize::new(0));
    let refreshes = Arc::new(AtomicUsize::new(0));
    let operation_attempts = attempts.clone();
    let refresh_count = refreshes.clone();
    let script = b"* OK ready\r\n\
        a1 OK Logged in\r\n\
        * LIST (\\HasNoChildren) \"/\" \"INBOX\"\r\n\
        a2 OK LIST done\r\n\
        * STATUS INBOX (MESSAGES 1 UNSEEN 0)\r\n\
        a3 OK STATUS done\r\n\
        a4 OK LOGOUT done\r\n";
    let result: Result<usize, chibi_mail::error::MailError> = run(imap::run_with_retry(
        true,
        || std::future::ready(Ok("old-token".to_string())),
        move || {
            refresh_count.fetch_add(1, Ordering::SeqCst);
            std::future::ready(Ok("new-token".to_string()))
        },
        move |token| {
            operation_attempts.fetch_add(1, Ordering::SeqCst);
            let result = if token == "old-token" {
                Err(chibi_mail::error::MailError::Imap(
                    "XOAUTH2: authentication failed".to_string(),
                ))
            } else {
                let (mut session, _) = scripted_session(script);
                let result = imap::list_mailboxes_in_session(&mut session).map(|mail| mail.len());
                let _ = session.logout();
                result
            };
            std::future::ready(result)
        },
    ));
    assert_eq!(result.unwrap(), 1);
    assert_eq!(attempts.load(Ordering::SeqCst), 2);
    assert_eq!(refreshes.load(Ordering::SeqCst), 1);
}

// __TESTS__
