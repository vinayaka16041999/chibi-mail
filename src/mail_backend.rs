use std::sync::Arc;

use chrono::{DateTime, Utc};

use crate::mail::{imap, mime, smtp};
use crate::state::{AppState, MessagesBatch, UiEvent};
use crate::types::{Mailbox, MailboxRole, MessageSummary};
use crate::workspace::{Folder, Location, Message};

#[derive(Clone, Debug)]
pub struct LiveMessageRef {
    pub account_id: String,
    pub mailbox: String,
    pub uid: u32,
}

pub fn live_id(account_id: &str, mailbox: &str, uid: u32) -> String {
    format!("{account_id}:{mailbox}:{uid}")
}

pub fn parse_date(value: &str) -> DateTime<Utc> {
    let timestamp = mime::parse_mail_date_ts(value).unwrap_or(0);
    DateTime::from_timestamp(timestamp, 0).unwrap_or(DateTime::UNIX_EPOCH)
}

fn location_for_mailbox(path: &str) -> Location {
    let lower = path.to_ascii_lowercase();
    if lower == "inbox" {
        Location::Inbox
    } else if lower.contains("sent") {
        Location::Sent
    } else if lower.contains("draft") {
        Location::Drafts
    } else if lower.contains("archive") || lower.contains("all mail") || lower == "\\all" {
        Location::Archive
    } else if lower == "[gmail]/bin"
        || lower.contains("trash")
        || lower.contains("deleted")
        || lower.contains("spam")
    {
        Location::Trash
    } else {
        Location::Other
    }
}

pub fn summary_to_workspace(
    summary: &MessageSummary,
    account_id: &str,
) -> (Message, LiveMessageRef) {
    let message = Message {
        id: live_id(account_id, &summary.mailbox, summary.uid),
        location: location_for_mailbox(&summary.mailbox),
        from_name: summary.from_name.clone(),
        from_email: summary.from_email.clone(),
        to: summary.to.clone(),
        subject: summary.subject.clone(),
        preview: summary.snippet.clone(),
        body: String::new(),
        received_at: parse_date(&summary.date),
        unread: summary.unread,
        starred: summary.flagged,
        attachments: Vec::new(),
        has_attachment: summary.has_attachment,
        cc: String::new(),
        body_html: String::new(),
        message_id: String::new(),
        in_reply_to: String::new(),
        references: Vec::new(),
    };
    let reference = LiveMessageRef {
        account_id: account_id.to_string(),
        mailbox: summary.mailbox.clone(),
        uid: summary.uid,
    };
    (message, reference)
}

pub fn message_to_workspace(
    message: &crate::types::Message,
    account_id: &str,
) -> (Message, LiveMessageRef) {
    let body = if message.body_text.trim().is_empty() {
        mime::html_to_text(&message.body_html)
    } else {
        message.body_text.clone()
    };
    let preview = body.lines().next().unwrap_or(&message.subject).to_string();
    let workspace_message = Message {
        id: live_id(account_id, &message.mailbox, message.uid),
        location: location_for_mailbox(&message.mailbox),
        from_name: message.from_name.clone(),
        from_email: message.from_email.clone(),
        to: message.to.clone(),
        subject: message.subject.clone(),
        preview,
        body,
        received_at: parse_date(&message.date),
        unread: message.unread,
        starred: message.flagged,
        attachments: message.attachments.clone(),
        has_attachment: !message.attachments.is_empty(),
        cc: message.cc.clone(),
        body_html: message.body_html.clone(),
        message_id: message.message_id.clone(),
        in_reply_to: message.in_reply_to.clone(),
        references: message.references.clone(),
    };
    let reference = LiveMessageRef {
        account_id: account_id.to_string(),
        mailbox: message.mailbox.clone(),
        uid: message.uid,
    };
    (workspace_message, reference)
}

pub fn includes_folder(role: MailboxRole, folder: Folder) -> bool {
    match folder {
        Folder::Inbox => role == MailboxRole::Inbox,
        Folder::Sent => role == MailboxRole::Sent,
        Folder::Drafts => role == MailboxRole::Drafts,
        Folder::Archive => matches!(role, MailboxRole::Archive | MailboxRole::All),
        Folder::Trash => role == MailboxRole::Trash,
        Folder::Other => role == MailboxRole::Other,
        Folder::Starred => !matches!(role, MailboxRole::Trash | MailboxRole::Spam),
    }
}

fn selected_mailboxes(mailboxes: &[Mailbox], folder: Folder) -> Vec<Mailbox> {
    let mut selected = mailboxes
        .iter()
        .filter(|mailbox| includes_folder(mailbox.role, folder))
        .cloned()
        .collect::<Vec<_>>();
    if selected.is_empty() && folder == Folder::Inbox {
        selected = mailboxes
            .iter()
            .filter(|mailbox| mailbox.path.eq_ignore_ascii_case("INBOX"))
            .cloned()
            .collect();
    }
    if selected.is_empty() && folder == Folder::Inbox {
        selected.push(Mailbox {
            path: "INBOX".to_string(),
            name: "INBOX".to_string(),
            role: MailboxRole::Inbox,
            unread: 0,
            total: 0,
        });
    }
    selected
}

fn search_mailboxes(mailboxes: &[Mailbox], folder: Folder) -> Vec<Mailbox> {
    let mut selected = selected_mailboxes(mailboxes, folder);
    for mailbox in mailboxes
        .iter()
        .filter(|mailbox| matches!(mailbox.role, MailboxRole::Archive | MailboxRole::All))
    {
        if !selected
            .iter()
            .any(|existing| existing.path.eq_ignore_ascii_case(&mailbox.path))
        {
            selected.push(mailbox.clone());
        }
    }
    selected
}

fn excluded_from_starred(path: &str, mailboxes: &[Mailbox]) -> bool {
    let lower = path.to_ascii_lowercase();
    mailboxes.iter().any(|mailbox| {
        mailbox.path.eq_ignore_ascii_case(path)
            && matches!(mailbox.role, MailboxRole::Trash | MailboxRole::Spam)
    }) || lower.contains("trash")
        || lower.contains("deleted")
        || lower.contains("spam")
        || lower.contains("junk")
        || lower == "[gmail]/bin"
}

fn cached_summaries(
    state: &AppState,
    account_id: &str,
    mailboxes: &[Mailbox],
    folder: Folder,
) -> Vec<MessageSummary> {
    let Ok(db) = state.db.lock() else {
        return Vec::new();
    };
    if folder == Folder::Starred {
        let mut summaries = db.list_starred(account_id, 100).unwrap_or_default();
        summaries.retain(|summary| !excluded_from_starred(&summary.mailbox, mailboxes));
        return summaries;
    }
    let paths = selected_mailboxes(mailboxes, folder)
        .iter()
        .map(|mailbox| mailbox.path.clone())
        .collect::<Vec<_>>();
    db.list_folder_summaries(account_id, &paths, 100)
        .unwrap_or_default()
}

fn cache_summaries(state: &AppState, account_id: &str, summaries: &[MessageSummary]) {
    let Ok(db) = state.db.lock() else {
        return;
    };
    for summary in summaries {
        let _ = db.upsert_message(account_id, summary, None, None);
    }
}

fn emit_summaries(
    tx: &std::sync::mpsc::Sender<UiEvent>,
    account_id: &str,
    folder: Folder,
    generation: u64,
    is_search: bool,
    mut summaries: Vec<MessageSummary>,
) {
    imap::sort_summaries_newest(&mut summaries);
    let summaries = deduplicate_summaries(summaries);
    let _ = tx.send(UiEvent::MessagesFor(MessagesBatch {
        account_id: account_id.to_string(),
        folder: folder.label().to_string(),
        generation,
        is_search,
        messages: summaries,
    }));
}

pub fn spawn_list_messages(
    state: Arc<AppState>,
    account_id: String,
    mailboxes: Vec<Mailbox>,
    folder: Folder,
    generation: u64,
) {
    let tx = state.tx.clone();
    let task_state = state.clone();
    state.spawn(async move {
        list_messages_task(task_state, tx, account_id, mailboxes, folder, generation).await;
    });
}

async fn list_messages_task(
    state: Arc<AppState>,
    tx: std::sync::mpsc::Sender<UiEvent>,
    account_id: String,
    mailboxes: Vec<Mailbox>,
    folder: Folder,
    generation: u64,
) {
    let selected = selected_mailboxes(&mailboxes, folder);
    let cached = cached_summaries(&state, &account_id, &mailboxes, folder);
    let had_cache = !cached.is_empty();
    if had_cache {
        emit_summaries(&tx, &account_id, folder, generation, false, cached.clone());
    }
    if std::env::var_os("CHIBI_MAIL_OFFLINE").is_some() {
        if !had_cache {
            emit_summaries(&tx, &account_id, folder, generation, false, Vec::new());
        }
        return;
    }

    let mut summaries = Vec::new();
    let mut failures = 0usize;
    if folder == Folder::Starred {
        match imap::search_starred(state.clone(), account_id.clone(), mailboxes.clone(), 100).await
        {
            Ok(messages) => {
                cache_summaries(&state, &account_id, &messages);
                summaries = messages;
            }
            Err(_) => failures += 1,
        }
    } else {
        for mailbox in &selected {
            match imap::list_messages(
                state.clone(),
                account_id.clone(),
                mailbox.path.clone(),
                50,
                0,
            )
            .await
            {
                Ok(messages) => {
                    cache_summaries(&state, &account_id, &messages);
                    summaries.extend(messages);
                }
                Err(_) => failures += 1,
            }
        }
    }

    let all_failed = if folder == Folder::Starred {
        failures > 0
    } else {
        failures == selected.len() && !selected.is_empty()
    };
    if all_failed && summaries.is_empty() {
        if !had_cache {
            let _ = tx.send(UiEvent::SyncErr(format!(
                "Could not load {} mail",
                folder.label().to_lowercase()
            )));
        }
        return;
    }
    emit_summaries(&tx, &account_id, folder, generation, false, summaries);
}

pub fn deduplicate_summaries(summaries: Vec<MessageSummary>) -> Vec<MessageSummary> {
    imap::deduplicate_summaries(summaries)
}

pub fn spawn_search_messages(
    state: Arc<AppState>,
    account_id: String,
    mailboxes: Vec<Mailbox>,
    folder: Folder,
    query: String,
    remote: bool,
    generation: u64,
) {
    let tx = state.tx.clone();
    let task_state = state.clone();
    state.spawn(async move {
        let selected = search_mailboxes(&mailboxes, folder);
        let paths = selected
            .iter()
            .map(|mailbox| mailbox.path.clone())
            .collect::<Vec<_>>();
        let local = task_state
            .db
            .lock()
            .ok()
            .and_then(|db| db.search_mailboxes(&account_id, &paths, &query, 100).ok())
            .unwrap_or_default();
        if !local.is_empty() {
            emit_summaries(&tx, &account_id, folder, generation, true, local.clone());
        }
        let offline = std::env::var_os("CHIBI_MAIL_OFFLINE").is_some();
        if !remote || offline {
            if local.is_empty() {
                emit_summaries(&tx, &account_id, folder, generation, true, local);
            }
            return;
        }

        let mut summaries = local;
        let mut failures = 0usize;
        for mailbox in &selected {
            let expression = imap::build_imap_search_query(&query);
            match imap::search_expression(
                task_state.clone(),
                account_id.clone(),
                mailbox.path.clone(),
                expression,
                50,
            )
            .await
            {
                Ok(messages) => {
                    cache_summaries(&task_state, &account_id, &messages);
                    summaries.extend(messages);
                }
                Err(_) => failures += 1,
            }
        }
        if failures == selected.len() && !selected.is_empty() && summaries.is_empty() {
            let _ = tx.send(UiEvent::SyncErr("Search failed".to_string()));
        } else {
            emit_summaries(&tx, &account_id, folder, generation, true, summaries);
        }
    });
}

#[doc(hidden)]
pub fn complete_send_draft(state: &AppState, draft_id: String, result: Result<(), String>) {
    let tx = state.tx.clone();
    match result {
        Ok(()) => {
            if draft_id.is_empty() {
                let _ = tx.send(UiEvent::SendOk(None));
                return;
            }
            let deletion = match state.db.lock() {
                Ok(db) => db.delete_draft(&draft_id).map_err(|e| e.to_string()),
                Err(e) => Err(e.to_string()),
            };
            match deletion {
                Ok(()) => {
                    state.record_cleared_draft(draft_id.clone());
                    let _ = tx.send(UiEvent::SendOk(Some(draft_id)));
                }
                Err(error) => {
                    let _ = tx.send(UiEvent::SendErr(error));
                }
            }
        }
        Err(error) => {
            let _ = tx.send(UiEvent::SendErr(error));
        }
    }
}

pub fn spawn_send_draft(state: Arc<AppState>, draft: crate::types::Draft) {
    let task_state = state.clone();
    state.spawn(async move {
        let draft_id = draft.id.clone();
        let result = smtp::send(task_state.clone(), draft)
            .await
            .map_err(|error| error.to_string());
        complete_send_draft(&task_state, draft_id, result);
    });
}

pub fn spawn_sync_account(
    state: Arc<AppState>,
    account_id: String,
    mailboxes: Vec<Mailbox>,
    folder: Folder,
) {
    let tx = state.tx.clone();
    let task_state = state.clone();
    state.spawn(async move {
        if std::env::var_os("CHIBI_MAIL_OFFLINE").is_some() {
            let _ = tx.send(UiEvent::SyncDone);
            return;
        }
        let lock = task_state.sync_lock(&account_id).await;
        let Ok(_guard) = lock.try_lock() else {
            return;
        };
        let selected = selected_mailboxes(&mailboxes, folder);
        let total = if folder == Folder::Starred {
            1
        } else {
            selected.len()
        };
        let mut failures = 0usize;
        if folder == Folder::Starred {
            match imap::search_starred(
                task_state.clone(),
                account_id.clone(),
                mailboxes.clone(),
                100,
            )
            .await
            {
                Ok(messages) => cache_summaries(&task_state, &account_id, &messages),
                Err(_) => failures += 1,
            }
        } else {
            for mailbox in &selected {
                match imap::list_messages(
                    task_state.clone(),
                    account_id.clone(),
                    mailbox.path.clone(),
                    50,
                    0,
                )
                .await
                {
                    Ok(messages) => cache_summaries(&task_state, &account_id, &messages),
                    Err(_) => failures += 1,
                }
            }
        }
        if total > 0 && failures == total {
            let _ = tx.send(UiEvent::SyncErr("Sync failed".to_string()));
        } else {
            let _ = tx.send(UiEvent::SyncDone);
        }
    });
}
