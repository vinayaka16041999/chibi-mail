use std::collections::HashMap;
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui;

use crate::mail;
use crate::mail_backend::{
    message_to_workspace, spawn_list_messages, summary_to_workspace, LiveMessageRef,
};
use crate::state::{AppState, UiEvent};
use crate::types::{AccountView, Mailbox, MailboxRole, Provider};
use crate::ui::{compose, message_list, reading_pane, settings, sidebar, theme, top_bar};
use crate::workspace::{Draft, Folder, Workspace};

pub struct ChibiApp {
    pub workspace: Workspace,
    pub appearance: theme::Theme,
    pub compose_open: bool,
    pub compose: Draft,
    pub compose_error: Option<String>,
    pub settings_open: bool,
    pub narrow_reader: bool,
    pub toast: Option<String>,
    toast_until: Option<Instant>,
    pub live: bool,
    live_state: Option<Arc<AppState>>,
    live_rx: Option<Receiver<UiEvent>>,
    pub live_accounts: Vec<AccountView>,
    pub live_account_id: Option<String>,
    pub live_mailboxes: Vec<Mailbox>,
    live_index: HashMap<String, LiveMessageRef>,
    live_initialized: bool,
    pub live_status: String,
    pub show_add_account: bool,
    pub new_account_provider: Provider,
    pub new_account_email: String,
    pub new_imap_host: String,
    pub new_smtp_host: String,
    pub new_password: String,
    pub auth_status: String,
}

impl ChibiApp {
    fn base() -> Self {
        Self {
            workspace: Workspace::demo(),
            appearance: theme::Theme::Light,
            compose_open: false,
            compose: Draft::default(),
            compose_error: None,
            settings_open: false,
            narrow_reader: false,
            toast: None,
            toast_until: None,
            live: false,
            live_state: None,
            live_rx: None,
            live_accounts: Vec::new(),
            live_account_id: None,
            live_mailboxes: Vec::new(),
            live_index: HashMap::new(),
            live_initialized: false,
            live_status: String::new(),
            show_add_account: false,
            new_account_provider: Provider::Custom,
            new_account_email: String::new(),
            new_imap_host: String::new(),
            new_smtp_host: String::new(),
            new_password: String::new(),
            auth_status: String::new(),
        }
    }

    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut app = Self::base();
        app.workspace.selected_id = Some("maya-week".to_string());
        theme::apply(&cc.egui_ctx, app.appearance);
        app
    }

    pub fn new_live(
        cc: &eframe::CreationContext<'_>,
        config_path: std::path::PathBuf,
        db_path: std::path::PathBuf,
    ) -> Self {
        let mut app = Self::base();
        app.live = true;
        app.workspace = Workspace::with_messages(Vec::new());
        app.live_status = "Loading live mail…".to_string();
        theme::apply(&cc.egui_ctx, app.appearance);
        match AppState::bootstrap_live(config_path, db_path) {
            Ok((state, rx)) => {
                app.live_state = Some(state);
                app.live_rx = Some(rx);
                app.refresh_live_accounts();
            }
            Err(error) => {
                app.live_status = format!("Live mail unavailable: {error}");
                app.toast = Some(app.live_status.clone());
            }
        }
        app
    }

    pub fn live_account_label(&self) -> String {
        self.live_accounts
            .iter()
            .find(|account| Some(account.id.as_str()) == self.live_account_id.as_deref())
            .map(|account| account.email.clone())
            .unwrap_or_else(|| "No live account".to_string())
    }

    pub fn live_db_path(&self) -> String {
        self.live_state
            .as_ref()
            .map(|state| state.db_path.display().to_string())
            .unwrap_or_else(|| "Unavailable".to_string())
    }

    fn refresh_live_accounts(&mut self) {
        let Some(state) = self.live_state.clone() else {
            return;
        };
        match mail::accounts::list(&state) {
            Ok(accounts) => {
                self.live_accounts = accounts;
                if self.live_account_id.is_none() {
                    self.live_account_id =
                        self.live_accounts.first().map(|account| account.id.clone());
                }
                self.live_status = if self.live_accounts.is_empty() {
                    "No accounts configured · add one in Settings".to_string()
                } else {
                    "Live mail · isolated profile".to_string()
                };
                if self.live_account_id.is_some() {
                    self.refresh_live_mailboxes();
                }
            }
            Err(error) => self.live_status = format!("Account error: {error}"),
        }
    }

    pub fn select_live_account(&mut self, account_id: String) {
        self.live_account_id = Some(account_id);
        self.live_mailboxes.clear();
        self.live_index.clear();
        self.workspace.messages.clear();
        self.workspace.selected_id = None;
        self.live_initialized = false;
        self.refresh_live_mailboxes();
    }

    fn refresh_live_mailboxes(&mut self) {
        let (Some(state), Some(account_id)) =
            (self.live_state.clone(), self.live_account_id.clone())
        else {
            return;
        };
        if std::env::var_os("CHIBI_MAIL_OFFLINE").is_some() {
            let mailboxes = [
                ("INBOX", MailboxRole::Inbox),
                ("Sent", MailboxRole::Sent),
                ("Drafts", MailboxRole::Drafts),
                ("Archive", MailboxRole::Archive),
                ("Trash", MailboxRole::Trash),
            ]
            .into_iter()
            .map(|(path, role)| Mailbox {
                path: path.to_string(),
                name: path.to_string(),
                role,
                unread: 0,
                total: 0,
            })
            .collect();
            let _ = state.tx.send(UiEvent::Mailboxes(mailboxes));
            return;
        }
        let tx = state.tx.clone();
        let task_state = state.clone();
        state.spawn(async move {
            match mail::imap::list_mailboxes(task_state.clone(), account_id).await {
                Ok(mailboxes) => {
                    let _ = tx.send(UiEvent::Mailboxes(mailboxes));
                }
                Err(error) => {
                    let _ = tx.send(UiEvent::Error(error.to_string()));
                }
            }
        });
    }

    fn load_live_folder(&mut self) {
        let (Some(state), Some(account_id)) =
            (self.live_state.clone(), self.live_account_id.clone())
        else {
            return;
        };
        let folder = self.workspace.folder;
        let mailboxes = self.live_mailboxes.clone();
        spawn_list_messages(state, account_id, mailboxes, folder);
    }

    pub fn search_live(&mut self) {
        if !self.live {
            return;
        }
        let query = self.workspace.search.trim().to_string();
        if query.is_empty() {
            self.load_live_folder();
            return;
        }
        let (Some(state), Some(account_id)) =
            (self.live_state.clone(), self.live_account_id.clone())
        else {
            return;
        };
        if std::env::var_os("CHIBI_MAIL_OFFLINE").is_some() {
            let result =
                state
                    .db
                    .lock()
                    .map_err(|error| error.to_string())
                    .and_then(|connection| {
                        connection
                            .search(&account_id, &query, 50)
                            .map_err(|error| error.to_string())
                    });
            match result {
                Ok(summaries) => self.apply_live_summaries(summaries),
                Err(error) => self.notify(error),
            }
            return;
        }
        if self.workspace.folder != Folder::Inbox {
            return;
        }
        let folder = self.workspace.folder;
        let tx = state.tx.clone();
        let task_state = state.clone();
        state.spawn(async move {
            match mail::imap::search(task_state.clone(), account_id, query).await {
                Ok(messages) => {
                    let _ = tx.send(UiEvent::MessagesFor(folder.label().to_string(), messages));
                }
                Err(error) => {
                    let _ = tx.send(UiEvent::Error(error.to_string()));
                }
            }
        });
    }

    fn load_live_message(&mut self, id: &str) {
        let Some(reference) = self.live_index.get(id).cloned() else {
            return;
        };
        let Some(state) = self.live_state.clone() else {
            return;
        };
        if std::env::var_os("CHIBI_MAIL_OFFLINE").is_some() {
            let result =
                state
                    .db
                    .lock()
                    .map_err(|error| error.to_string())
                    .and_then(|connection| {
                        connection
                            .get_message(&reference.account_id, &reference.mailbox, reference.uid)
                            .map_err(|error| error.to_string())
                    });
            match result {
                Ok(Some(message)) => self.apply_live_message(message),
                Ok(None) => {}
                Err(error) => self.notify(error),
            }
            return;
        }
        let tx = state.tx.clone();
        let fetch_state = state.clone();
        let flag_state = state.clone();
        let account_id = reference.account_id.clone();
        let mailbox = reference.mailbox.clone();
        let uid = reference.uid;
        state.spawn(async move {
            let result = mail::imap::fetch_message(
                fetch_state.clone(),
                account_id.clone(),
                mailbox.clone(),
                uid,
            )
            .await;
            if result.is_ok() {
                let _ =
                    mail::imap::set_flag(flag_state, account_id, mailbox, uid, "Seen", true).await;
            }
            match result {
                Ok(message) => {
                    let _ = tx.send(UiEvent::Message(Box::new(message)));
                }
                Err(error) => {
                    let _ = tx.send(UiEvent::Error(error.to_string()));
                }
            }
        });
    }

    fn apply_live_summaries(&mut self, summaries: Vec<crate::types::MessageSummary>) {
        let account_id = self.live_account_id.clone().unwrap_or_default();
        self.live_index.clear();
        let mut messages = Vec::new();
        for summary in summaries {
            if let Some(state) = self.live_state.clone() {
                if let Ok(connection) = state.db.lock() {
                    let _ = connection.upsert_message(&account_id, &summary, None, None);
                }
            }
            let (message, reference) = summary_to_workspace(&summary, &account_id);
            self.live_index.insert(message.id.clone(), reference);
            messages.push(message);
        }
        self.workspace.messages = messages;
        if self
            .workspace
            .selected_id
            .as_ref()
            .map(|id| {
                !self
                    .workspace
                    .messages
                    .iter()
                    .any(|message| &message.id == id)
            })
            .unwrap_or(false)
        {
            self.workspace.selected_id = None;
        }
    }

    fn apply_live_message(&mut self, message: crate::types::Message) {
        let reference = self.live_index.iter().find_map(|(id, reference)| {
            (reference.mailbox == message.mailbox && reference.uid == message.uid)
                .then(|| id.clone())
        });
        let account_id = reference
            .as_ref()
            .and_then(|id| self.live_index.get(id))
            .map(|reference| reference.account_id.clone())
            .or_else(|| self.live_account_id.clone())
            .unwrap_or_default();
        if let Some(state) = self.live_state.clone() {
            if let Ok(connection) = state.db.lock() {
                let _ = connection.upsert_full_message(&account_id, &message);
            }
        }
        let (updated, reference) = message_to_workspace(&message, &account_id);
        self.live_index.insert(updated.id.clone(), reference);
        if let Some(existing) = self
            .workspace
            .messages
            .iter_mut()
            .find(|existing| existing.id == updated.id)
        {
            *existing = updated;
        }
    }

    fn drain_live_events(&mut self) {
        let events = self
            .live_rx
            .as_mut()
            .map(|receiver| receiver.try_iter().collect::<Vec<_>>())
            .unwrap_or_default();
        for event in events {
            match event {
                UiEvent::Mailboxes(mailboxes) => {
                    self.live_mailboxes = mailboxes;
                    if !self.live_initialized {
                        self.live_initialized = true;
                        self.load_live_folder();
                    }
                }
                UiEvent::MessagesFor(folder, messages) => {
                    if self.workspace.folder.label() == folder {
                        self.apply_live_summaries(messages);
                    }
                }
                UiEvent::Message(message) => self.apply_live_message(*message),
                UiEvent::SendOk => {
                    self.compose_open = false;
                    self.compose_error = None;
                    self.notify("Message sent");
                    self.workspace.set_folder(Folder::Sent);
                    self.narrow_reader = false;
                    self.load_live_folder();
                }
                UiEvent::SendErr(error) => {
                    self.compose_error = Some(error.clone());
                    self.live_status = format!("Send failed: {error}");
                }
                UiEvent::AuthOk(account) => {
                    self.live_account_id = Some(account.id);
                    self.show_add_account = false;
                    self.auth_status.clear();
                    self.refresh_live_accounts();
                }
                UiEvent::AuthErr(error) => {
                    self.auth_status = format!("Sign-in failed: {error}");
                }
                UiEvent::SyncDone => self.load_live_folder(),
                UiEvent::SyncErr(error) | UiEvent::Error(error) => {
                    self.live_status = format!("Live mail: {error}");
                    self.notify(error);
                }
                UiEvent::Status(status) => self.live_status = status,
            }
        }
    }

    pub fn set_folder(&mut self, folder: Folder) {
        self.workspace.set_folder(folder);
        self.narrow_reader = false;
        if self.live {
            self.load_live_folder();
        }
    }

    pub fn select_message(&mut self, id: &str) {
        self.workspace.open(id);
        self.narrow_reader = true;
        if self.live {
            self.load_live_message(id);
        }
    }

    pub fn open_compose(&mut self) {
        self.compose = Draft::default();
        self.compose_error = None;
        self.compose_open = true;
    }

    pub fn open_reply(&mut self, all: bool) {
        let Some(message) = self.workspace.selected_message().cloned() else {
            return;
        };
        let to = if all && !message.to.is_empty() {
            format!("{}, {}", message.from_email, message.to)
        } else {
            message.from_email.clone()
        };
        self.compose = Draft::new(
            &to,
            &ensure_reply(&message.subject),
            &format!(
                "\n\n---\nOriginal message from {}\n{}",
                message.from_email, message.body
            ),
        );
        self.compose_error = None;
        self.compose_open = true;
    }

    pub fn open_forward(&mut self) {
        let Some(message) = self.workspace.selected_message().cloned() else {
            return;
        };
        self.compose = Draft::new(
            "",
            &ensure_forward(&message.subject),
            &format!(
                "\n\n---\nForwarded message from {}\n{}",
                message.from_email, message.body
            ),
        );
        self.compose_error = None;
        self.compose_open = true;
    }

    pub fn send_compose(&mut self) {
        if self.live && std::env::var_os("CHIBI_MAIL_OFFLINE").is_some() {
            self.compose_error = Some("Offline mode: SMTP sending is disabled".to_string());
            return;
        }
        if !self.live {
            match self.workspace.send_local(self.compose.clone()) {
                Ok(id) => {
                    self.compose_open = false;
                    self.compose_error = None;
                    self.workspace.set_folder(Folder::Sent);
                    self.workspace.open(&id);
                    self.narrow_reader = false;
                    self.notify("Demo message saved locally — nothing was sent");
                }
                Err(error) => self.compose_error = Some(error),
            }
            return;
        }

        let Some(account_id) = self.live_account_id.clone() else {
            self.compose_error = Some("Configure a live account first".to_string());
            return;
        };
        let Some(state) = self.live_state.clone() else {
            self.compose_error = Some("Live mail is unavailable".to_string());
            return;
        };
        let draft = self.compose.clone();
        let backend_draft = crate::types::Draft {
            id: String::new(),
            account_id,
            to: draft.to,
            cc: String::new(),
            bcc: String::new(),
            subject: draft.subject,
            body: draft.body,
            in_reply_to: String::new(),
            references: Vec::new(),
            is_reply: false,
        };
        self.live_status = "Sending via SMTP…".to_string();
        let tx = state.tx.clone();
        let task_state = state.clone();
        state.spawn(async move {
            match mail::smtp::send(task_state, backend_draft).await {
                Ok(()) => {
                    let _ = tx.send(UiEvent::SendOk);
                }
                Err(error) => {
                    let _ = tx.send(UiEvent::SendErr(error.to_string()));
                }
            }
        });
    }

    pub fn save_compose_draft(&mut self) {
        if !self.live {
            match self.workspace.save_draft(self.compose.clone()) {
                Ok(_) => {
                    self.compose_open = false;
                    self.compose_error = None;
                    self.notify("Draft saved in this local workspace");
                }
                Err(error) => self.compose_error = Some(error),
            }
            return;
        }

        let Some(account_id) = self.live_account_id.clone() else {
            self.compose_error = Some("Configure a live account first".to_string());
            return;
        };
        let Some(state) = self.live_state.clone() else {
            self.compose_error = Some("Live mail is unavailable".to_string());
            return;
        };
        let draft = self.compose.clone();
        let backend_draft = crate::types::Draft {
            id: format!("d-{}", chrono::Utc::now().timestamp_millis()),
            account_id,
            to: draft.to,
            cc: String::new(),
            bcc: String::new(),
            subject: draft.subject,
            body: draft.body,
            in_reply_to: String::new(),
            references: Vec::new(),
            is_reply: false,
        };
        let result = state
            .db
            .lock()
            .map_err(|error| error.to_string())
            .and_then(|connection| {
                connection
                    .save_draft(&backend_draft)
                    .map_err(|error| error.to_string())
            });
        match result {
            Ok(()) => {
                self.compose_open = false;
                self.compose_error = None;
                self.notify("Draft saved to the isolated SQLite database");
            }
            Err(error) => self.compose_error = Some(error),
        }
    }

    pub fn discard_compose(&mut self) {
        self.compose_open = false;
        self.compose_error = None;
    }

    pub fn toggle_star_selected(&mut self) {
        let Some(id) = self.workspace.selected_id.clone() else {
            return;
        };
        let Some(message) = self
            .workspace
            .messages
            .iter()
            .find(|message| message.id == id)
            .cloned()
        else {
            return;
        };
        if self.live {
            let Some(reference) = self.live_index.get(&id).cloned() else {
                return;
            };
            let Some(state) = self.live_state.clone() else {
                return;
            };
            let new_value = !message.starred;
            if std::env::var_os("CHIBI_MAIL_OFFLINE").is_some() {
                if let Ok(connection) = state.db.lock() {
                    let _ = connection.set_flag(
                        &reference.account_id,
                        &reference.mailbox,
                        reference.uid,
                        "flagged",
                        new_value,
                    );
                }
            } else {
                let tx = state.tx.clone();
                let task_state = state.clone();
                state.spawn(async move {
                    let _ = mail::imap::set_flag(
                        task_state,
                        reference.account_id,
                        reference.mailbox,
                        reference.uid,
                        "Flagged",
                        new_value,
                    )
                    .await
                    .map(|_| {
                        let _ = tx.send(UiEvent::SyncDone);
                    });
                });
            }
        }
        self.workspace.toggle_star(&id);
        self.notify(if message.starred {
            "Removed from Starred"
        } else {
            "Added to Starred"
        });
    }

    pub fn archive_selected(&mut self) {
        self.move_selected(MailboxRole::Archive);
    }

    pub fn trash_selected(&mut self) {
        self.move_selected(MailboxRole::Trash);
    }

    fn move_selected(&mut self, role: MailboxRole) {
        let Some(id) = self.workspace.selected_id.clone() else {
            return;
        };
        if self.live {
            let Some(reference) = self.live_index.get(&id).cloned() else {
                return;
            };
            let Some(target) = self
                .live_mailboxes
                .iter()
                .find(|mailbox| mailbox.role == role)
                .map(|mailbox| mailbox.path.clone())
            else {
                self.notify(if role == MailboxRole::Archive {
                    "No Archive folder for this account"
                } else {
                    "No Trash folder for this account"
                });
                return;
            };
            let Some(state) = self.live_state.clone() else {
                return;
            };
            if std::env::var_os("CHIBI_MAIL_OFFLINE").is_some() {
                let result =
                    state
                        .db
                        .lock()
                        .map_err(|error| error.to_string())
                        .and_then(|connection| {
                            connection
                                .move_message(
                                    &reference.account_id,
                                    &reference.mailbox,
                                    reference.uid,
                                    &target,
                                )
                                .map_err(|error| error.to_string())
                        });
                match result {
                    Ok(()) => {
                        if role == MailboxRole::Archive {
                            self.workspace.archive(&id);
                            self.notify("Moved to Archive");
                        } else {
                            self.workspace.trash(&id);
                            self.notify("Moved to Trash");
                        }
                        self.narrow_reader = false;
                    }
                    Err(error) => self.notify(error),
                }
                return;
            }
            let tx = state.tx.clone();
            let task_state = state.clone();
            state.spawn(async move {
                match mail::imap::move_message(
                    task_state,
                    reference.account_id,
                    reference.uid,
                    reference.mailbox,
                    target,
                )
                .await
                {
                    Ok(()) => {
                        let _ = tx.send(UiEvent::SyncDone);
                    }
                    Err(error) => {
                        let _ = tx.send(UiEvent::Error(error.to_string()));
                    }
                }
            });
            self.notify(if role == MailboxRole::Archive {
                "Moving to Archive"
            } else {
                "Moving to Trash"
            });
            return;
        }

        if role == MailboxRole::Archive {
            self.workspace.archive(&id);
            self.notify("Moved to Archive");
        } else {
            self.workspace.trash(&id);
            self.notify("Moved to Trash");
        }
        self.narrow_reader = false;
    }

    pub fn toggle_read_selected(&mut self) {
        let Some(id) = self.workspace.selected_id.clone() else {
            return;
        };
        let Some(message) = self
            .workspace
            .messages
            .iter()
            .find(|message| message.id == id)
            .cloned()
        else {
            return;
        };
        if self.live {
            let Some(reference) = self.live_index.get(&id).cloned() else {
                return;
            };
            let Some(state) = self.live_state.clone() else {
                return;
            };
            let seen = message.unread;
            if std::env::var_os("CHIBI_MAIL_OFFLINE").is_some() {
                if let Ok(connection) = state.db.lock() {
                    let _ = connection.set_flag(
                        &reference.account_id,
                        &reference.mailbox,
                        reference.uid,
                        "unread",
                        !seen,
                    );
                }
            } else {
                let tx = state.tx.clone();
                let task_state = state.clone();
                state.spawn(async move {
                    let _ = mail::imap::set_flag(
                        task_state,
                        reference.account_id,
                        reference.mailbox,
                        reference.uid,
                        "Seen",
                        seen,
                    )
                    .await
                    .map(|_| {
                        let _ = tx.send(UiEvent::SyncDone);
                    });
                });
            }
        }
        self.workspace.toggle_read(&id);
    }

    pub fn reset_demo(&mut self) {
        if self.live {
            self.load_live_folder();
            self.notify("Live mail refreshed");
            return;
        }
        self.workspace = Workspace::demo();
        self.workspace.selected_id = Some("maya-week".to_string());
        self.settings_open = false;
        self.narrow_reader = false;
        self.notify("Synthetic workspace restored");
    }

    pub fn start_add_account(&mut self) {
        let provider = self.new_account_provider;
        let email = self.new_account_email.trim().to_string();
        if email.is_empty() {
            self.auth_status = "Enter an email address".to_string();
            return;
        }
        if provider == Provider::Custom {
            let imap_host = self.new_imap_host.trim().to_string();
            let smtp_host = self.new_smtp_host.trim().to_string();
            let password = self.new_password.clone();
            if imap_host.is_empty() || smtp_host.is_empty() || password.is_empty() {
                self.auth_status = "Enter IMAP host, SMTP host and password".to_string();
                return;
            }
            let id = format!("custom-{}", chrono::Utc::now().timestamp_millis());
            let account = crate::types::Account {
                id: id.clone(),
                email: email.clone(),
                display_name: email,
                provider: Provider::Custom,
                imap_host,
                imap_port: 993,
                smtp_host,
                smtp_port: 587,
                auth: crate::types::AuthKind::Password,
                access_token: None,
                refresh_token: None,
                token_expiry: 0,
                password: Some(password),
                signature: String::new(),
            };
            let Some(state) = self.live_state.clone() else {
                self.auth_status = "Live mail is unavailable".to_string();
                return;
            };
            match mail::accounts::add(&state, account) {
                Ok(()) => {
                    self.show_add_account = false;
                    self.auth_status.clear();
                    self.live_account_id = Some(id);
                    self.refresh_live_accounts();
                }
                Err(error) => self.auth_status = format!("Could not add account: {error}"),
            }
            return;
        }

        let Some(state) = self.live_state.clone() else {
            self.auth_status = "Live mail is unavailable".to_string();
            return;
        };
        let client_id = mail::auth::resolve_client_id_for_state(&state, &provider);
        self.auth_status = "Opening browser…".to_string();
        let tx = state.tx.clone();
        let task_state = state.clone();
        state.spawn(async move {
            match mail::auth::begin_login(task_state, provider, email, client_id).await {
                Ok(url) => {
                    let _ = open::that(&url);
                    let _ = tx.send(UiEvent::Status(
                        "Finish sign-in in your browser".to_string(),
                    ));
                }
                Err(error) => {
                    let _ = tx.send(UiEvent::AuthErr(error.to_string()));
                }
            }
        });
    }

    pub fn notify(&mut self, message: impl Into<String>) {
        self.toast = Some(message.into());
        self.toast_until = Some(Instant::now() + Duration::from_secs(4));
    }

    fn expire_toast(&mut self) {
        if self
            .toast_until
            .map(|until| Instant::now() >= until)
            .unwrap_or(false)
        {
            self.toast = None;
            self.toast_until = None;
        }
    }

    fn show_toast(&self, ctx: &egui::Context) {
        let Some(message) = self.toast.as_deref() else {
            return;
        };
        let palette = theme::Palette::for_theme(self.appearance);
        egui::Area::new(egui::Id::new("local-toast"))
            .anchor(egui::Align2::RIGHT_BOTTOM, [-24.0, -24.0])
            .show(ctx, |ui| {
                egui::Frame::none()
                    .fill(palette.panel)
                    .stroke(egui::Stroke::new(1.0_f32, palette.border))
                    .rounding(12.0)
                    .inner_margin(egui::Margin::same(12.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.painter().circle_filled(
                                ui.cursor().min + egui::vec2(6.0, 10.0),
                                4.0,
                                palette.success,
                            );
                            ui.add_space(16.0);
                            ui.label(egui::RichText::new(message).color(palette.text).size(13.0));
                        });
                    });
            });
    }
}

impl eframe::App for ChibiApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.expire_toast();
        if self.live {
            self.drain_live_events();
        }
        if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            if self.compose_open {
                self.discard_compose();
            } else if self.settings_open {
                self.settings_open = false;
            } else if self.show_add_account {
                self.show_add_account = false;
            } else if self.narrow_reader {
                self.narrow_reader = false;
            }
        }

        let sidebar_palette = theme::Palette::for_theme(self.appearance);
        egui::SidePanel::left("app-sidebar")
            .exact_width(232.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(
                egui::Frame::none()
                    .fill(sidebar_palette.sidebar)
                    .inner_margin(0.0),
            )
            .show(ctx, |ui| sidebar::show(ui, self));
        egui::TopBottomPanel::top("workspace-top")
            .exact_height(76.0)
            .show(ctx, |ui| top_bar::show(ui, self));

        let narrow = ctx.screen_rect().width() < 1180.0;
        let reader_requested = self.workspace.selected_id.is_some();
        if narrow && reader_requested && self.narrow_reader {
            egui::CentralPanel::default().show(ctx, |ui| {
                reading_pane::show(ui, self, true);
            });
        } else {
            if !narrow && reader_requested {
                egui::SidePanel::right("message-reader")
                    .exact_width(440.0)
                    .show(ctx, |ui| reading_pane::show(ui, self, false));
            }
            egui::CentralPanel::default().show(ctx, |ui| {
                message_list::show(ui, self);
            });
        }

        if self.compose_open {
            compose::show(ctx, self);
        }
        if self.settings_open {
            settings::show(ctx, self);
        }
        if self.show_add_account {
            settings::show_add_account(ctx, self);
        }
        self.show_toast(ctx);
        ctx.request_repaint_after(Duration::from_millis(250));
    }
}

fn ensure_reply(subject: &str) -> String {
    if subject.to_ascii_lowercase().starts_with("re:") {
        subject.to_string()
    } else {
        format!("Re: {subject}")
    }
}

fn ensure_forward(subject: &str) -> String {
    let lower = subject.to_ascii_lowercase();
    if lower.starts_with("fwd:") || lower.starts_with("fw:") {
        subject.to_string()
    } else {
        format!("Fwd: {subject}")
    }
}
