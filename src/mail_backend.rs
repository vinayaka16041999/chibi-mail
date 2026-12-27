use std::collections::HashSet;
use std::sync::Arc;

use chrono::{DateTime, Utc};

use crate::mail::{imap, mime};
use crate::state::{AppState, UiEvent};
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

fn parse_date(value: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc2822(value)
        .map(|date| date.with_timezone(&Utc))
        .unwrap_or_else(|_| Utc::now())
}

fn location_for_mailbox(path: &str) -> Location {
    let lower = path.to_ascii_lowercase();
    if lower == "inbox" {
        Location::Inbox
    } else if lower.contains("sent") {
        Location::Sent
    } else if lower.contains("draft") {
        Location::Drafts
    } else if lower.contains("archive") || lower.contains("all mail") {
        Location::Archive
    } else if lower.contains("trash") || lower.contains("deleted") || lower.contains("spam") {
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
        attachment: None,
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
    let attachment = message
        .attachments
        .first()
        .map(|attachment| attachment.filename.clone());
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
        attachment,
    };
    let reference = LiveMessageRef {
        account_id: account_id.to_string(),
        mailbox: message.mailbox.clone(),
        uid: message.uid,
    };
    (workspace_message, reference)
}

fn includes_folder(role: MailboxRole, folder: Folder) -> bool {
    match folder {
        Folder::Inbox => role == MailboxRole::Inbox,
        Folder::Sent => role == MailboxRole::Sent,
        Folder::Drafts => role == MailboxRole::Drafts,
        Folder::Archive => role == MailboxRole::Archive,
        Folder::Trash => role == MailboxRole::Trash,
        Folder::Other => role == MailboxRole::Other,
        Folder::Starred => true,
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

pub fn spawn_list_messages(
    state: Arc<AppState>,
    account_id: String,
    mailboxes: Vec<Mailbox>,
    folder: Folder,
) {
    if std::env::var_os("CHIBI_MAIL_OFFLINE").is_some() {
        let task_state = state.clone();
        let tx = state.tx.clone();
        state.spawn(async move {
            let selected = selected_mailboxes(&mailboxes, folder);
            let mut summaries = Vec::new();
            let mut seen = HashSet::new();
            for mailbox in selected {
                if let Ok(messages) = task_state
                    .db
                    .lock()
                    .map_err(|error| error.to_string())
                    .and_then(|connection| {
                        connection
                            .list_messages(&account_id, &mailbox.path, 50, 0)
                            .map_err(|error| error.to_string())
                    })
                {
                    for summary in messages {
                        if seen.insert((summary.mailbox.clone(), summary.uid)) {
                            summaries.push(summary);
                        }
                    }
                }
            }
            let _ = tx.send(UiEvent::MessagesFor(folder.label().to_string(), summaries));
        });
        return;
    }

    let tx = state.tx.clone();
    let task_state = state.clone();
    state.spawn(async move {
        let selected = selected_mailboxes(&mailboxes, folder);

        let mut summaries = Vec::new();
        let mut seen = HashSet::new();
        let mut failures = 0usize;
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
                Ok(messages) => {
                    for summary in messages {
                        let key = (summary.mailbox.clone(), summary.uid);
                        if seen.insert(key) {
                            summaries.push(summary);
                        }
                    }
                }
                Err(_) => failures += 1,
            }
        }
        if failures == selected.len() && !selected.is_empty() {
            let _ = tx.send(UiEvent::SyncErr(format!(
                "Could not load {} mail",
                folder.label().to_lowercase()
            )));
        } else {
            let _ = tx.send(UiEvent::MessagesFor(folder.label().to_string(), summaries));
        }
    });
}
