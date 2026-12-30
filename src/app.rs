use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui;

use crate::mail;
use crate::mail_backend::{
    message_to_workspace, spawn_list_messages, spawn_search_messages, spawn_sync_account,
    summary_to_workspace, LiveMessageRef,
};
use crate::state::{AppState, UiEvent};
use crate::types::{AccountView, Attachment, Mailbox, MailboxRole, Provider, ThemeMode};
use crate::ui::{compose, message_list, reading_pane, settings, sidebar, theme, top_bar};
use crate::workspace::{Draft, Folder, Location, Workspace};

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
    pub live_generation: u64,
    pub pending_auth_account_id: Option<String>,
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

    pub theme_mode: ThemeMode,
    pub split_pane: bool,
    pub density_compact: bool,
    pub sync_interval_secs: u64,
    pub oauth_client_id_input: String,
    pub oauth_client_secret_input: String,
    pub oauth_manual_url: Option<String>,
    oauth_url_shared: Arc<std::sync::Mutex<Option<String>>>,
    pub pending_move: bool,
    pub live_drafts: HashMap<String, crate::types::Draft>,
    pub last_sync_at: Instant,
    pub search_debounce_at: Option<Instant>,
    pub pending_remote_search: bool,
    pub cached_folder_counts: HashMap<Folder, usize>,
    pub cached_inbox_unread: usize,
    pending_attachment: Option<(String, String, bool)>,
}

impl ChibiApp {
    pub fn base() -> Self {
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
            live_generation: 0,
            pending_auth_account_id: None,
            live_mailboxes: Vec::new(),
            live_index: HashMap::new(),
            live_initialized: false,
            live_status: String::new(),
            show_add_account: false,
            new_account_provider: Provider::Gmail,
            new_account_email: String::new(),
            new_imap_host: String::new(),
            new_smtp_host: String::new(),
            new_password: String::new(),
            auth_status: String::new(),
            theme_mode: ThemeMode::System,
            split_pane: true,
            density_compact: false,
            sync_interval_secs: 120,
            oauth_client_id_input: String::new(),
            oauth_client_secret_input: String::new(),
            oauth_manual_url: None,
            oauth_url_shared: Arc::new(std::sync::Mutex::new(None)),
            pending_move: false,
            live_drafts: HashMap::new(),
            last_sync_at: Instant::now(),
            search_debounce_at: None,
            pending_remote_search: false,
            cached_folder_counts: HashMap::new(),
            cached_inbox_unread: 0,
            pending_attachment: None,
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
        match AppState::bootstrap_live(config_path, db_path) {
            Ok((state, rx)) => {
                app.live_state = Some(state);
                app.live_rx = Some(rx);
                app.load_saved_settings();
                app.refresh_live_accounts();
            }
            Err(error) => {
                app.live_status = format!("Live mail unavailable: {error}");
                app.toast = Some(app.live_status.clone());
            }
        }
        app.appearance = app.theme_for_context(&cc.egui_ctx);
        theme::apply(&cc.egui_ctx, app.appearance);
        app
    }

    /// Construct an app around an isolated live state. This is useful for
    /// embedders and tests that provide their own temporary state paths.
    pub fn with_live_state(state: Arc<AppState>, rx: Receiver<UiEvent>) -> Self {
        let mut app = Self::base();
        app.live = true;
        app.workspace = Workspace::with_messages(Vec::new());
        app.live_state = Some(state);
        app.live_rx = Some(rx);
        app.load_saved_settings();
        if let Some(state) = app.live_state.clone() {
            if let Ok(accounts) = mail::accounts::list(&state) {
                app.live_account_id = accounts.first().map(|account| account.id.clone());
                app.live_accounts = accounts;
            }
        }
        app
    }

    pub fn live_state(&self) -> Option<Arc<AppState>> {
        self.live_state.clone()
    }

    fn theme_for_context(&self, ctx: &egui::Context) -> theme::Theme {
        match self.theme_mode {
            ThemeMode::Light => theme::Theme::Light,
            ThemeMode::Dark => theme::Theme::Dark,
            ThemeMode::System => {
                if ctx.style().visuals.dark_mode {
                    theme::Theme::Dark
                } else {
                    theme::Theme::Light
                }
            }
        }
    }

    fn load_saved_settings(&mut self) {
        let Some(state) = self.live_state.clone() else {
            return;
        };
        let Ok(config) = state.config.lock() else {
            return;
        };
        let settings = config.settings.clone();
        self.theme_mode = settings.theme;
        self.split_pane = settings.split_pane;
        self.density_compact = settings.density_compact;
        self.sync_interval_secs = settings.sync_interval_secs;
        self.oauth_client_id_input = settings.oauth_client_id.unwrap_or_default();
        self.oauth_client_secret_input = settings.oauth_client_secret.unwrap_or_default();
    }

    fn persist_settings(&mut self, update: impl FnOnce(&mut crate::types::Settings)) {
        let Some(state) = self.live_state.clone() else {
            return;
        };
        let result = match state.config.lock() {
            Ok(mut config) => {
                update(&mut config.settings);
                config.save_to(&state.config_path)
            }
            Err(error) => Err(crate::error::MailError::Other(error.to_string())),
        };
        if let Err(error) = result {
            self.notify(format!("Could not save settings: {error}"));
        }
    }

    pub fn set_theme_mode(&mut self, ctx: &egui::Context, mode: ThemeMode) {
        self.theme_mode = mode;
        self.persist_settings(|settings| settings.theme = mode);
        self.appearance = self.theme_for_context(ctx);
        theme::apply(ctx, self.appearance);
    }

    pub fn set_split_pane(&mut self, split: bool) {
        self.split_pane = split;
        self.persist_settings(|settings| settings.split_pane = split);
    }

    pub fn set_density_compact(&mut self, compact: bool) {
        self.density_compact = compact;
        self.persist_settings(|settings| settings.density_compact = compact);
    }

    pub fn set_sync_interval_secs(&mut self, secs: u64) {
        self.sync_interval_secs = secs;
        self.last_sync_at = Instant::now();
        self.persist_settings(|settings| settings.sync_interval_secs = secs);
    }

    pub fn save_oauth_credentials(&mut self) {
        let Some(state) = self.live_state.clone() else {
            self.notify("Live mail is unavailable".to_string());
            return;
        };
        let client_id = self.oauth_client_id_input.trim().to_string();
        let client_secret = self.oauth_client_secret_input.clone();
        let result = match state.config.lock() {
            Ok(mut config) => {
                config.settings.oauth_client_id = (!client_id.is_empty()).then_some(client_id);
                config.settings.oauth_client_secret =
                    (!client_secret.is_empty()).then_some(client_secret);
                config.save_to(&state.config_path)
            }
            Err(error) => Err(crate::error::MailError::Other(error.to_string())),
        };
        match result {
            Ok(()) => self.notify("OAuth settings saved"),
            Err(error) => self.notify(format!("Could not save OAuth settings: {error}")),
        }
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

    pub fn active_email(&self) -> String {
        self.live_accounts
            .iter()
            .find(|account| Some(account.id.as_str()) == self.live_account_id.as_deref())
            .map(|account| account.email.clone())
            .unwrap_or_else(|| "alex@example.test".to_string())
    }

    pub fn account_auth_status(&self, account_id: &str) -> String {
        let Some(state) = self.live_state.clone() else {
            return String::new();
        };
        let Ok(config) = state.config.lock() else {
            return String::new();
        };
        let metadata = config.auth_metadata(account_id);
        if metadata.needs_reconnect {
            return "Needs reconnect".to_string();
        }
        let Some(account) = config
            .accounts
            .iter()
            .find(|account| account.id == account_id)
        else {
            return "Account removed".to_string();
        };
        if account.auth == crate::types::AuthKind::Password {
            return "Password authentication".to_string();
        }
        if account.provider != Provider::Custom
            && !metadata.granted_scopes.is_empty()
            && !mail::auth::has_required_mail_scope(
                &account.provider,
                &metadata.granted_scopes.join(" "),
            )
        {
            return "Missing mail scope · reconnect".to_string();
        }
        if account.provider != Provider::Custom && metadata.granted_scopes.is_empty() {
            return "Reconnect required".to_string();
        }
        "Authenticated".to_string()
    }

    fn refresh_live_accounts(&mut self) {
        let Some(state) = self.live_state.clone() else {
            return;
        };
        match mail::accounts::list(&state) {
            Ok(accounts) => {
                self.live_accounts = accounts;
                let active_exists = self
                    .live_account_id
                    .as_ref()
                    .is_some_and(|id| self.live_accounts.iter().any(|account| &account.id == id));
                if !active_exists {
                    self.live_account_id =
                        self.live_accounts.first().map(|account| account.id.clone());
                }
                self.live_status = if self.live_accounts.is_empty() {
                    "No accounts configured · add one in Settings".to_string()
                } else {
                    "Live mail · saved profile".to_string()
                };
                if self.live_account_id.is_some() {
                    self.refresh_live_mailboxes();
                }
                self.refresh_cached_counts();
            }
            Err(error) => self.live_status = format!("Account error: {error}"),
        }
    }

    pub fn select_live_account(&mut self, account_id: String) {
        self.live_generation += 1;
        self.live_account_id = Some(account_id);
        self.live_mailboxes.clear();
        self.live_index.clear();
        self.live_drafts.clear();
        self.workspace.messages.clear();
        self.workspace.selected_id = None;
        self.live_initialized = false;
        self.refresh_live_mailboxes();
    }

    pub fn refresh_live_mailboxes(&mut self) {
        let (Some(state), Some(account_id)) =
            (self.live_state.clone(), self.live_account_id.clone())
        else {
            return;
        };
        if std::env::var_os("CHIBI_MAIL_OFFLINE").is_some() {
            let cached_paths = state
                .db
                .lock()
                .ok()
                .and_then(|db| db.list_distinct_mailboxes(&account_id).ok())
                .unwrap_or_default();
            let mut paths = cached_paths;
            if paths.is_empty() {
                paths = ["INBOX", "Sent", "Drafts", "Archive", "Trash"]
                    .into_iter()
                    .map(str::to_string)
                    .collect();
            } else if !paths.iter().any(|path| path.eq_ignore_ascii_case("INBOX")) {
                paths.insert(0, "INBOX".to_string());
            }
            let mailboxes = if let Ok(db) = state.db.lock() {
                paths
                    .into_iter()
                    .map(|path| {
                        let role = mail::imap::infer_role(&path);
                        let unread = db.count_unread(&account_id, &path).unwrap_or(0);
                        let total = db.count_messages(&account_id, &path).unwrap_or(0);
                        Mailbox {
                            name: path.clone(),
                            path,
                            role,
                            unread,
                            total,
                        }
                    })
                    .collect()
            } else {
                paths
                    .into_iter()
                    .map(|path| {
                        let role = mail::imap::infer_role(&path);
                        Mailbox {
                            name: path.clone(),
                            path,
                            role,
                            unread: 0,
                            total: 0,
                        }
                    })
                    .collect()
            };
            let _ = state.tx.send(UiEvent::Mailboxes(account_id, mailboxes));
            return;
        }
        let tx = state.tx.clone();
        let task_state = state.clone();
        let task_account_id = account_id.clone();
        state.spawn(async move {
            match mail::imap::list_mailboxes(task_state.clone(), task_account_id.clone()).await {
                Ok(mailboxes) => {
                    let _ = tx.send(UiEvent::Mailboxes(task_account_id, mailboxes));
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
        if self.workspace.folder == Folder::Drafts {
            self.load_local_drafts();
        }
        let folder = self.workspace.folder;
        let mailboxes = self.live_mailboxes.clone();
        spawn_list_messages(state, account_id, mailboxes, folder, self.live_generation);
    }

    pub fn search_live(&mut self) {
        self.live_generation += 1;
        if !self.live {
            return;
        }
        let query = self.workspace.search.trim().to_string();
        if query.is_empty() {
            self.workspace.live_search_active = false;
            self.pending_remote_search = false;
            self.search_debounce_at = None;
            self.load_live_folder();
            return;
        }
        let (Some(state), Some(account_id)) =
            (self.live_state.clone(), self.live_account_id.clone())
        else {
            return;
        };
        self.workspace.live_search_active = true;
        self.workspace.selected_id = None;
        self.narrow_reader = false;
        let folder = self.workspace.folder;
        let mailboxes = self.live_mailboxes.clone();
        spawn_search_messages(
            state,
            account_id,
            mailboxes,
            folder,
            query,
            false,
            self.live_generation,
        );
        self.pending_remote_search = true;
        self.search_debounce_at = Some(Instant::now() + Duration::from_millis(400));
    }

    pub fn search_live_remote_now(&mut self) {
        self.live_generation += 1;
        if !self.live {
            return;
        }
        self.pending_remote_search = false;
        self.search_debounce_at = None;
        let query = self.workspace.search.trim().to_string();
        if query.is_empty() {
            self.workspace.live_search_active = false;
            self.load_live_folder();
            return;
        }
        let (Some(state), Some(account_id)) =
            (self.live_state.clone(), self.live_account_id.clone())
        else {
            return;
        };
        self.workspace.live_search_active = true;
        let folder = self.workspace.folder;
        let mailboxes = self.live_mailboxes.clone();
        spawn_search_messages(
            state,
            account_id,
            mailboxes,
            folder,
            query,
            true,
            self.live_generation,
        );
    }

    pub fn trigger_manual_sync(&mut self) {
        if std::env::var_os("CHIBI_MAIL_OFFLINE").is_some() {
            self.load_live_folder();
            self.live_status = "Offline · showing cached mail".to_string();
            return;
        }
        let (Some(state), Some(account_id)) =
            (self.live_state.clone(), self.live_account_id.clone())
        else {
            return;
        };
        self.last_sync_at = Instant::now();
        self.live_status = "Syncing mail…".to_string();
        spawn_sync_account(
            state,
            account_id,
            self.live_mailboxes.clone(),
            self.workspace.folder,
        );
    }

    pub fn load_live_message(&mut self, id: &str) {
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
                Ok(Some(mut message)) => {
                    if message.unread {
                        if let Ok(connection) = state.db.lock() {
                            let _ = connection.set_flag(
                                &reference.account_id,
                                &reference.mailbox,
                                reference.uid,
                                "unread",
                                false,
                            );
                        }
                        message.unread = false;
                        self.mark_mailbox_read(&reference);
                        self.apply_live_message(message);
                        self.refresh_cached_counts();
                    } else {
                        self.apply_live_message(message);
                    }
                }
                Ok(None) => self.notify("Message is not available in the local cache"),
                Err(error) => self.notify(error),
            }
            return;
        }
        let mut was_unread = false;
        if let Some(message) = self
            .workspace
            .messages
            .iter_mut()
            .find(|message| message.id == id)
        {
            was_unread = message.unread;
            message.unread = false;
        }
        if was_unread {
            self.mark_mailbox_read(&reference);
        }
        if let Ok(connection) = state.db.lock() {
            let _ = connection.set_flag(
                &reference.account_id,
                &reference.mailbox,
                reference.uid,
                "unread",
                false,
            );
        }
        self.refresh_cached_counts();
        let tx = state.tx.clone();
        let fetch_state = state.clone();
        let flag_state = state.clone();
        let account_id = reference.account_id.clone();
        let mailbox = reference.mailbox.clone();
        let uid = reference.uid;
        state.spawn(async move {
            let _ = mail::imap::set_flag(
                flag_state,
                account_id.clone(),
                mailbox.clone(),
                uid,
                "Seen",
                true,
            )
            .await;
            let result = mail::imap::fetch_message(fetch_state, account_id, mailbox, uid).await;
            match result {
                Ok(mut message) => {
                    message.unread = false;
                    let _ = tx.send(UiEvent::Message(Box::new(message)));
                }
                Err(error) => {
                    let _ = tx.send(UiEvent::Error(error.to_string()));
                }
            }
        });
    }

    pub fn apply_live_summaries(&mut self, summaries: Vec<crate::types::MessageSummary>) {
        let account_id = self.live_account_id.clone().unwrap_or_default();
        let existing_details = self
            .workspace
            .messages
            .iter()
            .filter(|message| has_loaded_details(message))
            .map(|message| (message.id.clone(), message.clone()))
            .collect::<HashMap<String, crate::workspace::Message>>();
        self.live_index.clear();
        let mut messages = Vec::new();
        for summary in summaries {
            if let Some(state) = self.live_state.clone() {
                if let Ok(connection) = state.db.lock() {
                    let _ = connection.upsert_message(&account_id, &summary, None, None);
                }
            }
            let (mut message, reference) = summary_to_workspace(&summary, &account_id);
            if let Some(existing) = existing_details.get(&message.id) {
                message.body = existing.body.clone();
                message.body_html = existing.body_html.clone();
                message.cc = existing.cc.clone();
                message.attachments = existing.attachments.clone();
                message.message_id = existing.message_id.clone();
                message.in_reply_to = existing.in_reply_to.clone();
                message.references = existing.references.clone();
                message.has_attachment = message.has_attachment || !existing.attachments.is_empty();
                if message.preview.is_empty() {
                    message.preview = existing.preview.clone();
                }
            } else if let Some(full) = self.cached_full_message(&account_id, &summary) {
                let (mut hydrated, _) = message_to_workspace(&full, &account_id);
                hydrated.unread = summary.unread;
                hydrated.starred = summary.flagged;
                hydrated.has_attachment |= summary.has_attachment;
                if !summary.snippet.is_empty() {
                    hydrated.preview = summary.snippet.clone();
                }
                message = hydrated;
            }
            self.live_index.insert(message.id.clone(), reference);
            messages.push(message);
        }
        if self.workspace.folder == Folder::Drafts {
            self.load_local_drafts();
            for local in self.local_draft_messages() {
                if let Some(existing) = messages.iter_mut().find(|message| message.id == local.id) {
                    *existing = local;
                } else {
                    messages.push(local);
                }
            }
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
        self.refresh_cached_counts();
    }

    fn cached_full_message(
        &self,
        account_id: &str,
        summary: &crate::types::MessageSummary,
    ) -> Option<crate::types::Message> {
        let state = self.live_state.clone()?;
        let full = state
            .db
            .lock()
            .ok()?
            .get_message(account_id, &summary.mailbox, summary.uid)
            .ok()
            .flatten()?;
        if full.body_text.is_empty()
            && full.body_html.is_empty()
            && full.attachments.is_empty()
            && full.cc.is_empty()
            && full.message_id.is_empty()
        {
            None
        } else {
            Some(full)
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
        } else {
            self.workspace.messages.push(updated);
        }
        self.process_pending_attachment();
    }

    pub fn drain_live_events(&mut self) {
        let shared_url = self
            .oauth_url_shared
            .lock()
            .ok()
            .and_then(|mut url| url.take());
        if let Some(url) = shared_url {
            self.oauth_manual_url = Some(url);
            self.live_status =
                "Finish sign-in in your browser or copy the URL from Settings.".to_string();
        }
        let events = self
            .live_rx
            .as_mut()
            .map(|receiver| receiver.try_iter().collect::<Vec<_>>())
            .unwrap_or_default();
        for event in events {
            match event {
                UiEvent::Mailboxes(account_id, mailboxes) => {
                    if Some(account_id.as_str()) != self.live_account_id.as_deref() {
                        continue;
                    }
                    self.live_mailboxes = mailboxes;
                    if !self.live_initialized {
                        self.live_initialized = true;
                        self.load_live_folder();
                    }
                    self.refresh_cached_counts();
                }
                UiEvent::MessagesFor(batch) => {
                    if Some(batch.account_id.as_str()) != self.live_account_id.as_deref()
                        || batch.folder.as_str() != self.workspace.folder.label()
                        || batch.generation != self.live_generation
                        || batch.is_search != self.workspace.live_search_active
                    {
                        continue;
                    }
                    self.apply_live_summaries(batch.messages);
                }
                UiEvent::Message(message) => self.apply_live_message(*message),
                UiEvent::SendOk(draft_id) => {
                    if let Some(draft_id) = draft_id {
                        self.live_drafts.remove(&format!("draft:{draft_id}"));
                        self.workspace.delete_draft(&draft_id);
                    }
                    self.compose_open = false;
                    self.compose_error = None;
                    self.notify("Message sent");
                    self.workspace.set_folder(Folder::Sent);
                    self.narrow_reader = false;
                    self.load_live_folder();
                }
                UiEvent::SendErr(error) => {
                    self.compose_open = true;
                    self.compose_error = Some(error.clone());
                    self.live_status = format!("Send failed: {error}");
                }
                UiEvent::AuthOk(account) => {
                    self.pending_auth_account_id = None;
                    self.live_account_id = Some(account.id);
                    self.show_add_account = false;
                    self.auth_status.clear();
                    self.oauth_manual_url = None;
                    self.refresh_live_accounts();
                }
                UiEvent::AuthErr(error) => {
                    let pending_account_id = self.pending_auth_account_id.take();
                    let kind = mail::auth::classify_auth_error(&error);
                    let action = match kind {
                        mail::auth::AuthErrorKind::MissingClientConfig => {
                            "Check the OAuth client ID and secret in Settings."
                        }
                        mail::auth::AuthErrorKind::MissingMailScope => {
                            "Reconnect this account and approve mail access."
                        }
                        mail::auth::AuthErrorKind::ExpiredOrRevoked => {
                            "Reconnect this account in Settings."
                        }
                        mail::auth::AuthErrorKind::NetworkOrTransient => {
                            "Check your connection and try again."
                        }
                        mail::auth::AuthErrorKind::Other => "Open Settings to review this account.",
                    };
                    self.auth_status = format!("Sign-in failed: {error}\n{action}");
                    self.live_status = self.auth_status.clone();
                    if matches!(
                        kind,
                        mail::auth::AuthErrorKind::MissingMailScope
                            | mail::auth::AuthErrorKind::ExpiredOrRevoked
                    ) {
                        if let (Some(state), Some(account_id)) =
                            (self.live_state.clone(), pending_account_id.as_deref())
                        {
                            if let Ok(mut config) = state.config.lock() {
                                let mut metadata = config.auth_metadata(account_id);
                                metadata.needs_reconnect = true;
                                config.set_auth_metadata(account_id.to_string(), metadata);
                                let _ = config.save_to(&state.config_path);
                            }
                        }
                    }
                    if let Some(state) = self.live_state.clone() {
                        if let Ok(accounts) = mail::accounts::list(&state) {
                            self.live_accounts = accounts;
                        }
                    }
                }
                UiEvent::SyncDone => {
                    self.pending_move = false;
                    self.refresh_cached_counts();
                    if !self.workspace.live_search_active {
                        self.load_live_folder();
                    }
                }
                UiEvent::SyncErr(error) | UiEvent::Error(error) => {
                    self.live_status = format!("Live mail: {error}");
                    self.notify(error);
                }
                UiEvent::Status(status) => self.live_status = status,
            }
        }
    }

    pub fn set_folder(&mut self, folder: Folder) {
        self.live_generation += 1;
        self.workspace.set_folder(folder);
        self.narrow_reader = false;
        self.pending_remote_search = false;
        self.search_debounce_at = None;
        if self.live {
            self.load_live_folder();
        }
    }

    pub fn select_message(&mut self, id: &str) {
        if self.live {
            if let Some(draft) = self.live_drafts.get(id).cloned() {
                self.open_backend_draft(draft);
                return;
            }
        } else if let Some(message) = self
            .workspace
            .messages
            .iter()
            .find(|message| message.id == id && message.location == Location::Drafts)
            .cloned()
        {
            self.open_workspace_draft(&message);
            return;
        }
        if !self.live {
            self.workspace.open(id);
        }
        self.workspace.selected_id = Some(id.to_string());
        self.narrow_reader = true;
        if self.live {
            self.load_live_message(id);
        }
    }

    fn open_backend_draft(&mut self, draft: crate::types::Draft) {
        self.compose = Draft {
            draft_id: Some(draft.id.clone()),
            to: draft.to,
            cc: draft.cc,
            bcc: draft.bcc,
            subject: draft.subject,
            body: draft.body,
            in_reply_to: draft.in_reply_to,
            references: draft.references,
            is_reply: draft.is_reply,
        };
        self.compose_error = None;
        self.compose_open = true;
        self.narrow_reader = false;
    }

    fn open_workspace_draft(&mut self, message: &crate::workspace::Message) {
        self.compose = Draft {
            draft_id: Some(message.id.trim_start_matches("draft:").to_string()),
            to: message.to.clone(),
            cc: message.cc.clone(),
            bcc: String::new(),
            subject: if message.subject == "(no subject)" {
                String::new()
            } else {
                message.subject.clone()
            },
            body: message.body.clone(),
            in_reply_to: message.in_reply_to.clone(),
            references: message.references.clone(),
            is_reply: false,
        };
        self.compose_error = None;
        self.compose_open = true;
        self.narrow_reader = false;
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
        let mut compose = Draft::new(
            &message.from_email,
            &ensure_reply(&message.subject),
            &format!(
                "\n\n---\nOriginal message from {}\n{}",
                message.from_email, message.body
            ),
        );
        compose.is_reply = true;
        compose.in_reply_to = if message.message_id.is_empty() {
            message.in_reply_to.clone()
        } else {
            message.message_id.clone()
        };
        compose.references = message.references.clone();
        if !message.message_id.is_empty() && !compose.references.contains(&message.message_id) {
            compose.references.push(message.message_id.clone());
        }
        if all {
            let own_email = self.active_email();
            let mut used = HashSet::new();
            let mut to = Vec::new();
            let mut cc = Vec::new();
            add_recipient(&message.from_email, &own_email, &mut used, &mut to);
            for recipients in [&message.to, &message.cc] {
                for token in recipient_tokens(recipients) {
                    add_recipient(&token, &own_email, &mut used, &mut cc);
                }
            }
            if to.is_empty() && !cc.is_empty() {
                to.push(cc.remove(0));
            }
            compose.to = to.join(", ");
            compose.cc = cc.join(", ");
        }
        self.compose = compose;
        self.compose_error = None;
        self.compose_open = true;
    }

    pub fn open_forward(&mut self) {
        let Some(message) = self.workspace.selected_message().cloned() else {
            return;
        };
        let mut compose = Draft::new(
            "",
            &ensure_forward(&message.subject),
            &format!(
                "\n\n---\nForwarded message from {}\n{}",
                message.from_email, message.body
            ),
        );
        compose.is_reply = true;
        self.compose = compose;
        self.compose_error = None;
        self.compose_open = true;
    }

    fn backend_draft(&self, account_id: String, id: String) -> crate::types::Draft {
        crate::types::Draft {
            id,
            account_id,
            to: self.compose.to.clone(),
            cc: self.compose.cc.clone(),
            bcc: self.compose.bcc.clone(),
            subject: self.compose.subject.clone(),
            body: self.compose.body.clone(),
            in_reply_to: self.compose.in_reply_to.clone(),
            references: self.compose.references.clone(),
            is_reply: self.compose.is_reply,
        }
    }

    pub fn send_compose(&mut self) {
        if let Err(error) = self.compose.validate() {
            self.compose_error = Some(error);
            return;
        }
        if self.live && std::env::var_os("CHIBI_MAIL_OFFLINE").is_some() {
            self.compose_error = Some("Offline mode: SMTP sending is disabled".to_string());
            return;
        }
        if !self.live {
            let draft_id = self.compose.draft_id.clone();
            match self.workspace.send_local(self.compose.clone()) {
                Ok(id) => {
                    if let Some(draft_id) = draft_id {
                        self.workspace.delete_draft(&draft_id);
                    }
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
        let draft_id = self.compose.draft_id.clone().unwrap_or_default();
        let backend_draft = self.backend_draft(account_id, draft_id);
        self.live_status = "Sending via SMTP…".to_string();
        crate::mail_backend::spawn_send_draft(state, backend_draft);
    }

    pub fn save_compose_draft(&mut self) {
        if self.compose.draft_id.is_none() {
            self.compose.draft_id = Some(format!("d-{}", chrono::Utc::now().timestamp_millis()));
        }
        if !self.live {
            match self.workspace.save_draft(self.compose.clone()) {
                Ok(id) => {
                    self.compose.draft_id = Some(id);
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
        let draft_id = self.compose.draft_id.clone().unwrap_or_default();
        let backend_draft = self.backend_draft(account_id.clone(), draft_id.clone());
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
                self.live_drafts
                    .insert(format!("draft:{draft_id}"), backend_draft);
                self.upsert_local_draft(&draft_id);
                self.compose_open = false;
                self.compose_error = None;
                self.notify("Draft saved to the local SQLite database");
                self.refresh_cached_counts();
                if self.workspace.folder == Folder::Drafts {
                    self.load_live_folder();
                }
            }
            Err(error) => self.compose_error = Some(error),
        }
    }

    fn upsert_local_draft(&mut self, draft_id: &str) {
        let Some(draft) = self.live_drafts.get(&format!("draft:{draft_id}")).cloned() else {
            return;
        };
        let message = workspace_draft_message(&self.active_email(), draft);
        if let Some(existing) = self
            .workspace
            .messages
            .iter_mut()
            .find(|message| message.id == format!("draft:{draft_id}"))
        {
            *existing = message;
        } else {
            self.workspace.messages.push(message);
        }
    }

    fn load_local_drafts(&mut self) {
        let (Some(state), Some(account_id)) =
            (self.live_state.clone(), self.live_account_id.clone())
        else {
            return;
        };
        let drafts = state
            .db
            .lock()
            .ok()
            .and_then(|db| db.list_drafts(&account_id).ok())
            .unwrap_or_default();
        self.live_drafts = drafts
            .into_iter()
            .map(|draft| (format!("draft:{}", draft.id), draft))
            .collect();
        if self.workspace.folder == Folder::Drafts {
            self.workspace.messages.retain(|message| {
                !(message.location == Location::Drafts && message.id.starts_with("draft:"))
            });
            self.workspace.messages.extend(self.local_draft_messages());
        }
    }

    fn local_draft_messages(&self) -> Vec<crate::workspace::Message> {
        let mut drafts = self.live_drafts.iter().collect::<Vec<_>>();
        drafts.sort_by(|a, b| a.0.cmp(b.0));
        drafts
            .into_iter()
            .map(|(id, draft)| {
                let mut message = workspace_draft_message(&self.active_email(), draft.clone());
                message.id = id.clone();
                message
            })
            .collect()
    }

    pub fn delete_draft(&mut self, id: &str) {
        let raw_id = id.strip_prefix("draft:").unwrap_or(id).to_string();
        if self.live {
            if let Some(state) = self.live_state.clone() {
                match state.db.lock() {
                    Ok(db) => {
                        if let Err(error) = db.delete_draft(&raw_id) {
                            self.notify(error.to_string());
                            return;
                        }
                    }
                    Err(error) => {
                        self.notify(error.to_string());
                        return;
                    }
                }
            }
            self.live_drafts.remove(&format!("draft:{raw_id}"));
            self.workspace.delete_draft(id);
            self.workspace.delete_draft(&raw_id);
        } else {
            self.workspace.delete_draft(id);
            self.workspace.delete_draft(&raw_id);
        }
        if self.compose.draft_id.as_deref().is_some_and(|draft_id| {
            draft_id == raw_id || draft_id == id || format!("draft:{draft_id}") == id
        }) {
            self.compose_open = false;
            self.compose = Draft::default();
        }
        self.notify("Draft deleted");
        self.refresh_cached_counts();
        if self.workspace.folder == Folder::Drafts && self.live {
            self.load_live_folder();
        }
    }

    pub fn delete_compose_draft(&mut self) {
        if let Some(draft_id) = self.compose.draft_id.clone() {
            self.delete_draft(&draft_id);
        } else {
            self.compose_open = false;
        }
    }

    pub fn discard_compose(&mut self) {
        self.compose_open = false;
        self.compose_error = None;
    }

    pub fn toggle_star(&mut self, id: &str) {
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
            let Some(reference) = self.live_index.get(id).cloned() else {
                return;
            };
            let Some(state) = self.live_state.clone() else {
                return;
            };
            let new_value = !message.starred;
            if let Ok(connection) = state.db.lock() {
                let _ = connection.set_flag(
                    &reference.account_id,
                    &reference.mailbox,
                    reference.uid,
                    "flagged",
                    new_value,
                );
            }
            if std::env::var_os("CHIBI_MAIL_OFFLINE").is_none() {
                let tx = state.tx.clone();
                let task_state = state.clone();
                state.spawn(async move {
                    if let Err(error) = mail::imap::set_flag(
                        task_state,
                        reference.account_id,
                        reference.mailbox,
                        reference.uid,
                        "Flagged",
                        new_value,
                    )
                    .await
                    {
                        let _ = tx.send(UiEvent::Error(error.to_string()));
                    } else {
                        let _ = tx.send(UiEvent::SyncDone);
                    }
                });
            }
        }
        self.workspace.toggle_star(id);
        self.notify(if message.starred {
            "Removed from Starred"
        } else {
            "Added to Starred"
        });
    }

    pub fn toggle_star_selected(&mut self) {
        if let Some(id) = self.workspace.selected_id.clone() {
            self.toggle_star(&id);
        }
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
                        self.workspace.selected_id = None;
                        self.narrow_reader = false;
                    }
                    Err(error) => self.notify(error),
                }
                return;
            }
            self.workspace.selected_id = None;
            self.narrow_reader = false;
            self.pending_move = true;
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
        self.workspace.selected_id = None;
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
            let was_unread = message.unread;
            if let Ok(connection) = state.db.lock() {
                let _ = connection.set_flag(
                    &reference.account_id,
                    &reference.mailbox,
                    reference.uid,
                    "unread",
                    !was_unread,
                );
            }
            self.workspace.toggle_read(&id);
            self.refresh_cached_counts();
            if std::env::var_os("CHIBI_MAIL_OFFLINE").is_some() {
                return;
            }
            let tx = state.tx.clone();
            let task_state = state.clone();
            state.spawn(async move {
                if mail::imap::set_flag(
                    task_state,
                    reference.account_id,
                    reference.mailbox,
                    reference.uid,
                    "Seen",
                    was_unread,
                )
                .await
                .is_ok()
                {
                    let _ = tx.send(UiEvent::SyncDone);
                }
            });
            return;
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
        self.pending_auth_account_id = None;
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
        if std::env::var_os("CHIBI_MAIL_OFFLINE").is_some() {
            self.auth_status = "Offline mode: account sign-in is disabled".to_string();
            return;
        }
        let client_id = mail::auth::resolve_client_id_for_state(&state, &provider);
        self.auth_status = "Opening browser…".to_string();
        self.oauth_manual_url = None;
        if let Ok(mut url) = self.oauth_url_shared.lock() {
            *url = None;
        }
        let oauth_url_shared = self.oauth_url_shared.clone();
        let tx = state.tx.clone();
        let task_state = state.clone();
        state.spawn(async move {
            match mail::auth::begin_login(task_state, provider, email, client_id).await {
                Ok(url) => {
                    if let Ok(mut slot) = oauth_url_shared.lock() {
                        *slot = Some(url.clone());
                    }
                    if open::that(&url).is_err() {
                        let _ = tx.send(UiEvent::Status(
                            "Browser could not be opened; copy the sign-in URL from Settings."
                                .to_string(),
                        ));
                    } else {
                        let _ = tx.send(UiEvent::Status(
                            "Finish sign-in in your browser".to_string(),
                        ));
                    }
                }
                Err(error) => {
                    let _ = tx.send(UiEvent::AuthErr(error.to_string()));
                }
            }
        });
    }

    pub fn start_reconnect_account(&mut self, account_id: &str) {
        self.pending_auth_account_id = Some(account_id.to_string());
        if std::env::var_os("CHIBI_MAIL_OFFLINE").is_some() {
            self.pending_auth_account_id = None;
            self.auth_status = "Offline mode: account sign-in is disabled".to_string();
            return;
        }
        let Some(state) = self.live_state.clone() else {
            self.auth_status = "Live mail is unavailable".to_string();
            return;
        };
        let account = match mail::accounts::get(&state, account_id) {
            Ok(account) => account,
            Err(error) => {
                self.auth_status = error.to_string();
                return;
            }
        };
        let client_id = mail::auth::resolve_client_id_for_state(&state, &account.provider);
        let tx = state.tx.clone();
        let task_state = state.clone();
        self.oauth_manual_url = None;
        if let Ok(mut url) = self.oauth_url_shared.lock() {
            *url = None;
        }
        let oauth_url_shared = self.oauth_url_shared.clone();
        self.auth_status = "Opening browser…".to_string();
        state.spawn(async move {
            match mail::auth::begin_login(task_state, account.provider, account.email, client_id)
                .await
            {
                Ok(url) => {
                    if let Ok(mut slot) = oauth_url_shared.lock() {
                        *slot = Some(url.clone());
                    }
                    if open::that(&url).is_err() {
                        let _ = tx.send(UiEvent::Status(
                            "Browser could not be opened; copy the sign-in URL from Settings."
                                .to_string(),
                        ));
                    } else {
                        let _ = tx.send(UiEvent::Status(
                            "Finish sign-in in your browser".to_string(),
                        ));
                    }
                }
                Err(error) => {
                    let _ = tx.send(UiEvent::AuthErr(error.to_string()));
                }
            }
        });
    }

    pub fn remove_account(&mut self, account_id: &str) {
        let Some(state) = self.live_state.clone() else {
            return;
        };
        if let Err(error) = mail::accounts::remove(&state, account_id) {
            self.notify(error.to_string());
            return;
        }
        if self.live_account_id.as_deref() == Some(account_id) {
            self.live_account_id = None;
            self.live_mailboxes.clear();
            self.live_index.clear();
            self.live_drafts.clear();
            self.workspace.messages.clear();
            self.workspace.selected_id = None;
            self.narrow_reader = false;
        }
        self.refresh_live_accounts();
        self.notify("Account removed");
    }

    pub fn save_attachment(&mut self, message_id: &str, part_id: &str) {
        self.attachment_action(message_id, part_id, false);
    }

    pub fn open_attachment(&mut self, message_id: &str, part_id: &str) {
        self.attachment_action(message_id, part_id, true);
    }

    fn attachment_action(&mut self, message_id: &str, part_id: &str, open_after_save: bool) {
        let Some(attachment) = self.attachment(message_id, part_id) else {
            self.notify("Attachment is not available".to_string());
            return;
        };
        if attachment.data.is_none() {
            if self.live
                && std::env::var_os("CHIBI_MAIL_OFFLINE").is_none()
                && self.live_index.contains_key(message_id)
            {
                self.pending_attachment =
                    Some((message_id.to_string(), part_id.to_string(), open_after_save));
                self.notify("Loading attachment…".to_string());
                self.load_live_message(message_id);
                return;
            }
            self.notify(
                "Attachment data is unavailable; open the message online first".to_string(),
            );
            return;
        }
        self.write_attachment(&attachment, open_after_save);
    }

    fn attachment(&self, message_id: &str, part_id: &str) -> Option<Attachment> {
        self.workspace
            .messages
            .iter()
            .find(|message| message.id == message_id)?
            .attachments
            .iter()
            .find(|attachment| attachment.part_id == part_id)
            .cloned()
    }

    fn process_pending_attachment(&mut self) {
        let Some((message_id, part_id, open_after_save)) = self.pending_attachment.take() else {
            return;
        };
        if let Some(attachment) = self.attachment(&message_id, &part_id) {
            if attachment.data.is_some() {
                self.write_attachment(&attachment, open_after_save);
                return;
            }
        }
        self.notify("Attachment data is still unavailable after loading the message".to_string());
    }

    fn write_attachment(&mut self, attachment: &Attachment, open_after_save: bool) {
        let Some(bytes) = attachment.data.clone() else {
            self.notify("Attachment data is unavailable".to_string());
            return;
        };
        let directory = if let Some(state) = self.live_state.clone() {
            state
                .db_path
                .parent()
                .unwrap_or_else(|| Path::new("/tmp"))
                .join("downloads")
        } else {
            std::env::temp_dir().join("chibimail-downloads")
        };
        let filename = safe_attachment_filename(attachment);
        let result = (|| -> Result<PathBuf, String> {
            std::fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
            let path = directory.join(&filename);
            let temporary = directory.join(format!(
                ".{}.{}.tmp",
                filename,
                chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
            ));
            std::fs::write(&temporary, bytes).map_err(|error| error.to_string())?;
            if let Err(error) = std::fs::rename(&temporary, &path) {
                let _ = std::fs::remove_file(&temporary);
                return Err(error.to_string());
            }
            Ok(path)
        })();
        match result {
            Ok(path) => {
                if open_after_save {
                    if let Err(error) = open::that(path.to_string_lossy().as_ref()) {
                        self.notify(format!(
                            "Saved to {} but could not open it: {error}",
                            path.display()
                        ));
                        return;
                    }
                }
                self.notify(format!("Attachment saved to {}", path.display()));
            }
            Err(error) => self.notify(format!("Could not save attachment: {error}")),
        }
    }

    fn mark_mailbox_read(&mut self, reference: &LiveMessageRef) {
        for mailbox in &mut self.live_mailboxes {
            if mailbox.role == MailboxRole::Inbox
                && mailbox.path.eq_ignore_ascii_case(&reference.mailbox)
                && mailbox.unread > 0
            {
                mailbox.unread -= 1;
            }
        }
    }

    fn refresh_cached_counts(&mut self) {
        let (Some(state), Some(account_id)) =
            (self.live_state.clone(), self.live_account_id.clone())
        else {
            return;
        };
        let Ok(db) = state.db.lock() else {
            return;
        };
        let mut counts = HashMap::new();
        let mut inbox_unread = 0usize;
        for folder in Folder::ALL {
            let mut total = 0usize;
            let mut has_metadata = false;
            let mut paths = Vec::new();
            for mailbox in &self.live_mailboxes {
                if !crate::mail_backend::includes_folder(mailbox.role, folder) {
                    continue;
                }
                paths.push(mailbox.path.clone());
                has_metadata = true;
                if folder == Folder::Inbox {
                    inbox_unread += mailbox.unread as usize;
                }
                if folder != Folder::Starred && folder != Folder::Drafts {
                    total += mailbox.total as usize;
                }
            }
            if folder == Folder::Drafts {
                total = db
                    .list_drafts(&account_id)
                    .map(|drafts| drafts.len())
                    .unwrap_or(total);
            } else if folder == Folder::Starred {
                total = db
                    .list_starred(&account_id, 10_000)
                    .map(|messages| messages.len())
                    .unwrap_or(total);
            } else if total == 0 && !paths.is_empty() {
                total = db
                    .list_folder_summaries(&account_id, &paths, 10_000)
                    .map(|messages| messages.len())
                    .unwrap_or(total);
            } else if !has_metadata && folder == Folder::Inbox {
                total = 0;
            }
            counts.insert(folder, total);
        }
        if inbox_unread == 0 && !self.live_mailboxes.is_empty() {
            let paths = self
                .live_mailboxes
                .iter()
                .filter(|mailbox| mailbox.role == MailboxRole::Inbox)
                .map(|mailbox| mailbox.path.clone())
                .collect::<Vec<_>>();
            inbox_unread = paths
                .iter()
                .filter_map(|path| db.count_unread(&account_id, path).ok())
                .sum::<u32>() as usize;
        }
        drop(db);
        self.cached_folder_counts = counts;
        self.cached_inbox_unread = inbox_unread;
    }

    fn process_debounce(&mut self) {
        let due = self
            .search_debounce_at
            .map(|deadline| Instant::now() >= deadline)
            .unwrap_or(false);
        if due && self.pending_remote_search {
            self.search_live_remote_now();
        }
    }

    fn process_periodic_sync(&mut self) {
        if !self.live || self.sync_interval_secs == 0 {
            return;
        }
        if self.last_sync_at.elapsed() >= Duration::from_secs(self.sync_interval_secs) {
            self.trigger_manual_sync();
        }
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

fn has_loaded_details(message: &crate::workspace::Message) -> bool {
    !message.body.is_empty()
        || !message.body_html.is_empty()
        || !message.attachments.is_empty()
        || !message.cc.is_empty()
        || !message.message_id.is_empty()
}

fn workspace_draft_message(
    account_email: &str,
    draft: crate::types::Draft,
) -> crate::workspace::Message {
    let body = draft.body.clone();
    let subject = if draft.subject.trim().is_empty() {
        "(no subject)".to_string()
    } else {
        draft.subject.clone()
    };
    crate::workspace::Message {
        id: format!("draft:{}", draft.id),
        location: Location::Drafts,
        from_name: "Draft".to_string(),
        from_email: account_email.to_string(),
        to: draft.to,
        subject: subject.clone(),
        preview: body.lines().next().unwrap_or(&subject).to_string(),
        body,
        received_at: chrono::Utc::now(),
        unread: false,
        starred: false,
        attachments: Vec::new(),
        has_attachment: false,
        cc: draft.cc,
        body_html: String::new(),
        message_id: String::new(),
        in_reply_to: draft.in_reply_to,
        references: draft.references,
    }
}

fn recipient_tokens(value: &str) -> Vec<String> {
    let mut result = Vec::new();
    let mut start = 0usize;
    let mut quoted = false;
    let mut escaped = false;
    let mut angle_depth = 0usize;
    for (index, ch) in value.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            '<' if !quoted => angle_depth += 1,
            '>' if !quoted => angle_depth = angle_depth.saturating_sub(1),
            ',' | ';' if !quoted && angle_depth == 0 => {
                let token = value[start..index].trim();
                if !token.is_empty() {
                    result.push(token.to_string());
                }
                start = index + ch.len_utf8();
            }
            _ => {}
        }
    }
    let token = value[start..].trim();
    if !token.is_empty() {
        result.push(token.to_string());
    }
    result
}

fn recipient_email(token: &str) -> String {
    if let Ok(mut mailboxes) = mail::smtp::parse_address_list(token) {
        if let Some(mailbox) = mailboxes.pop() {
            return mailbox.email.to_string();
        }
    }
    token
        .rsplit_once('<')
        .and_then(|(_, rest)| rest.strip_suffix('>'))
        .unwrap_or(token)
        .trim()
        .to_string()
}

fn add_recipient(
    token: &str,
    own_email: &str,
    used: &mut HashSet<String>,
    output: &mut Vec<String>,
) {
    let token = token.trim();
    if token.is_empty() {
        return;
    }
    let email = recipient_email(token);
    if email.is_empty()
        || email.eq_ignore_ascii_case(own_email)
        || !used.insert(email.to_ascii_lowercase())
    {
        return;
    }
    output.push(token.to_string());
}

fn safe_attachment_filename(attachment: &Attachment) -> String {
    let raw = attachment.filename.trim();
    let file_name = Path::new(raw)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let rejected = raw.is_empty()
        || raw == ".."
        || raw.contains("..")
        || raw.contains('/')
        || raw.contains('\\')
        || file_name != raw;
    if !rejected {
        return raw.to_string();
    }
    let part = attachment
        .part_id
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else {
                '_'
            }
        })
        .collect::<String>();
    format!(
        "attachment-{}.bin",
        if part.is_empty() { "part" } else { &part }
    )
}

impl eframe::App for ChibiApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.expire_toast();
        if self.live {
            self.drain_live_events();
            self.process_debounce();
            self.process_periodic_sync();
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
            .exact_height(top_bar::panel_height(ctx.screen_rect().width()))
            .show(ctx, |ui| top_bar::show(ui, self));

        let narrow = ctx.screen_rect().width() < 1180.0;
        let reader_requested = self.workspace.selected_id.is_some();
        let reader_visible = reader_requested && self.narrow_reader && (narrow || !self.split_pane);
        if reader_visible {
            egui::CentralPanel::default().show(ctx, |ui| {
                reading_pane::show(ui, self, narrow || !self.split_pane);
            });
        } else {
            if !narrow && self.split_pane && reader_requested {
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
