use std::sync::mpsc::Receiver;
use std::sync::Arc;

use eframe::egui;

use crate::mail;
use crate::state::{AppState, UiEvent};
use crate::types::{
    Account, AccountView, AuthKind, Draft, Mailbox, Message, MessageSummary, Provider,
};

#[derive(PartialEq, Clone, Copy, Debug)]
pub enum View {
    Mail,
}

/// The whole application: UI state + a handle to the shared async backend.
pub struct ChibiApp {
    state: Arc<AppState>,
    rx: Receiver<UiEvent>,

    // --- account / mailbox / message state ---
    pub accounts: Vec<AccountView>,
    pub selected_account: Option<String>,
    pub mailboxes: Vec<Mailbox>,
    pub selected_mailbox: Option<usize>,
    pub messages: Vec<MessageSummary>,
    pub selected_message: Option<usize>,
    pub current_message: Option<Message>,

    // --- compose ---
    pub compose_open: bool,
    pub compose: Draft,

    // --- overlays ---
    pub show_settings: bool,
    pub show_add_account: bool,

    // --- add-account form ---
    pub new_account_provider: Provider,
    pub new_account_email: String,
    pub new_imap_host: String,
    pub new_smtp_host: String,
    pub new_password: String,
    pub auth_status: String,

    // --- misc UI ---
    pub search_query: String,
    pub dark: bool,
    pub status: String,
}

impl ChibiApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        std::panic::set_hook(Box::new(|info| {
            eprintln!("[chibi-mail] PANIC: {info}");
        }));
        crate::ui::theme::apply(&cc.egui_ctx, false);

        let (state, rx) = AppState::bootstrap();
        let mut app = Self {
            state: state.clone(),
            rx,
            accounts: Vec::new(),
            selected_account: None,
            mailboxes: Vec::new(),
            selected_mailbox: None,
            messages: Vec::new(),
            selected_message: None,
            current_message: None,
            compose_open: false,
            compose: Draft::default(),
            show_settings: false,
            show_add_account: false,
            new_account_provider: Provider::Gmail,
            new_account_email: String::new(),
            new_imap_host: String::new(),
            new_smtp_host: String::new(),
            new_password: String::new(),
            auth_status: String::new(),
            search_query: String::new(),
            dark: false,
            status: String::new(),
        };
        app.refresh_accounts();
        eprintln!(
            "[chibi-mail] new(): {} accounts, selected={:?}",
            app.accounts.len(),
            app.selected_account
        );
        if app.selected_account.is_some() {
            app.refresh_mailboxes();
        }
        app
    }

    // ------------------------------------------------------------------
    // Account / mailbox / message actions
    // ------------------------------------------------------------------

    pub fn refresh_accounts(&mut self) {
        self.accounts = mail::accounts::list(&self.state).unwrap_or_default();
        if self.selected_account.is_none() {
            self.selected_account = self.accounts.first().map(|a| a.id.clone());
        }
    }

    pub fn refresh_mailboxes(&mut self) {
        let Some(acct_id) = self.selected_account.clone() else {
            self.mailboxes = Vec::new();
            return;
        };
        let tx = self.state.tx.clone();
        let state = self.state.clone();
        self.state.spawn(async move {
            match mail::imap::list_mailboxes(state, acct_id).await {
                Ok(mbs) => {
                    eprintln!("[chibi-mail] sending Mailboxes({})", mbs.len());
                    let _ = tx.send(UiEvent::Mailboxes(mbs));
                }
                Err(e) => {
                    let _ = tx.send(UiEvent::Error(e.to_string()));
                }
            }
        });
    }

    pub fn select_mailbox(&mut self, idx: usize) {
        self.selected_mailbox = Some(idx);
        self.selected_message = None;
        self.current_message = None;
        self.messages = Vec::new();

        let Some(acct_id) = self.selected_account.clone() else {
            return;
        };
        let Some(mb) = self.mailboxes.get(idx) else {
            return;
        };
        let mb_path = mb.path.clone();

        let tx = self.state.tx.clone();
        let state = self.state.clone();
        self.state.spawn(async move {
            match mail::imap::list_messages(state, acct_id, mb_path, 50, 0).await {
                Ok(msgs) => {
                    let _ = tx.send(UiEvent::Messages(msgs));
                }
                Err(e) => {
                    let _ = tx.send(UiEvent::Error(e.to_string()));
                }
            }
        });
    }

    pub fn select_message(&mut self, idx: usize) {
        self.selected_message = Some(idx);
        let Some(acct_id) = self.selected_account.clone() else {
            return;
        };
        let Some(m) = self.messages.get(idx) else {
            return;
        };
        let uid = m.uid;
        let mb = m.mailbox.clone();

        let tx = self.state.tx.clone();
        let state = self.state.clone();
        self.state.spawn(async move {
            match mail::imap::fetch_message(state, acct_id, mb, uid).await {
                Ok(msg) => {
                    eprintln!("[chibi-mail] fetch_message ok: {}", msg.subject);
                    let _ = tx.send(UiEvent::Message(Box::new(msg)));
                }
                Err(e) => {
                    eprintln!("[chibi-mail] fetch_message err: {e}");
                    let _ = tx.send(UiEvent::Error(e.to_string()));
                }
            }
        });
    }

    pub fn run_search(&mut self) {
        let query = self.search_query.trim().to_string();
        if query.is_empty() {
            return;
        }
        let Some(acct_id) = self.selected_account.clone() else {
            return;
        };
        let tx = self.state.tx.clone();
        let state = self.state.clone();
        self.state.spawn(async move {
            match mail::imap::search(state, acct_id, query).await {
                Ok(msgs) => {
                    let _ = tx.send(UiEvent::Messages(msgs));
                }
                Err(e) => {
                    let _ = tx.send(UiEvent::Error(e.to_string()));
                }
            }
        });
    }

    pub fn toggle_read(&mut self, idx: usize, read: bool) {
        let Some(acct_id) = self.selected_account.clone() else {
            return;
        };
        let Some(m) = self.messages.get(idx) else {
            return;
        };
        let uid = m.uid;
        let mb = m.mailbox.clone();
        let tx = self.state.tx.clone();
        let state = self.state.clone();
        self.state.spawn(async move {
            let _ = mail::imap::set_flag(state, acct_id, mb, uid, "Seen", !read)
                .await
                .map(|_| tx.send(UiEvent::SyncDone));
        });
    }

    pub fn toggle_flag(&mut self, idx: usize, flagged: bool) {
        let Some(acct_id) = self.selected_account.clone() else {
            return;
        };
        let Some(m) = self.messages.get(idx) else {
            return;
        };
        let uid = m.uid;
        let mb = m.mailbox.clone();
        let tx = self.state.tx.clone();
        let state = self.state.clone();
        self.state.spawn(async move {
            let _ = mail::imap::set_flag(state, acct_id, mb, uid, "Flagged", !flagged)
                .await
                .map(|_| tx.send(UiEvent::SyncDone));
        });
    }

    pub fn archive_selected(&mut self) {
        let Some(acct_id) = self.selected_account.clone() else {
            return;
        };
        let Some(m) = self.messages.get(self.selected_message.unwrap_or(0)) else {
            return;
        };
        let uid = m.uid;
        let from = m.mailbox.clone();
        // Archive target: the account's Archive folder. Never fall back to
        // INBOX — that would move the message straight back into the inbox.
        let Some(to) = self
            .mailboxes
            .iter()
            .find(|mb| matches!(mb.role, crate::types::MailboxRole::Archive))
            .map(|mb| mb.path.clone())
        else {
            self.status = "No Archive folder for this account".to_string();
            return;
        };

        let tx = self.state.tx.clone();
        let state = self.state.clone();
        self.state.spawn(async move {
            match mail::imap::move_message(state, acct_id, uid, from, to).await {
                Ok(()) => {
                    let _ = tx.send(UiEvent::SyncDone);
                }
                Err(e) => {
                    let _ = tx.send(UiEvent::Error(e.to_string()));
                }
            }
        });
    }

    pub fn delete_selected(&mut self) {
        let Some(acct_id) = self.selected_account.clone() else {
            return;
        };
        let Some(m) = self.messages.get(self.selected_message.unwrap_or(0)) else {
            return;
        };
        let uid = m.uid;
        let from = m.mailbox.clone();
        // Delete is a move to Trash so it stays recoverable — never a bare
        // +FLAGS \Deleted + expunge that destroys the message permanently.
        let Some(to) = self
            .mailboxes
            .iter()
            .find(|mb| matches!(mb.role, crate::types::MailboxRole::Trash))
            .map(|mb| mb.path.clone())
        else {
            self.status = "No Trash folder for this account".to_string();
            return;
        };

        let tx = self.state.tx.clone();
        let state = self.state.clone();
        self.state.spawn(async move {
            match mail::imap::move_message(state, acct_id, uid, from, to).await {
                Ok(()) => {
                    let _ = tx.send(UiEvent::SyncDone);
                }
                Err(e) => {
                    let _ = tx.send(UiEvent::Error(e.to_string()));
                }
            }
        });
    }

    // ------------------------------------------------------------------
    // Compose
    // ------------------------------------------------------------------

    pub fn open_compose(&mut self) {
        self.compose = Draft::default();
        if let Some(acct) = self.selected_account.clone() {
            self.compose.account_id = acct;
        }
        self.compose_open = true;
    }

    pub fn open_reply(&mut self, all: bool) {
        let Some(msg) = self.current_message.clone() else {
            return;
        };
        let my_email = self
            .accounts
            .iter()
            .find(|a| Some(a.id.as_str()) == self.selected_account.as_deref())
            .map(|a| a.email.clone())
            .unwrap_or_default();

        // Reply-all gathers every human recipient (To + Cc), deduped and
        // without our own address; a plain reply goes only to the sender.
        let to = if all {
            let mut parts: Vec<String> = Vec::new();
            for field in [&msg.to, &msg.cc] {
                for addr in field.split([',', ';']) {
                    let a = addr.trim();
                    if a.is_empty() || a.eq_ignore_ascii_case(&my_email) {
                        continue;
                    }
                    if !parts.iter().any(|p| p.eq_ignore_ascii_case(a)) {
                        parts.push(a.to_string());
                    }
                }
            }
            if parts.is_empty() {
                msg.from_email.clone()
            } else {
                parts.join(", ")
            }
        } else {
            msg.from_email.clone()
        };

        self.compose = Draft {
            id: String::new(),
            account_id: self.selected_account.clone().unwrap_or_default(),
            to,
            cc: String::new(),
            bcc: String::new(),
            subject: ensure_reply(&msg.subject),
            body: format!("\n\n-------- Original message --------\nFrom: {}\nSubject: {}\n", msg.from_email, msg.subject),
            in_reply_to: msg.message_id.clone(),
            references: msg.references.clone(),
            is_reply: true,
        };
        self.compose_open = true;
    }

    pub fn open_forward(&mut self) {
        let Some(msg) = self.current_message.clone() else {
            return;
        };
        self.compose = Draft {
            id: String::new(),
            account_id: self.selected_account.clone().unwrap_or_default(),
            to: String::new(),
            cc: String::new(),
            bcc: String::new(),
            subject: ensure_fwd(&msg.subject),
            body: format!("\n\n-------- Forwarded message --------\nFrom: {}\nSubject: {}\n", msg.from_email, msg.subject),
            in_reply_to: String::new(),
            references: Vec::new(),
            is_reply: false,
        };
        self.compose_open = true;
    }

    pub fn send_draft(&mut self) {
        let draft = self.compose.clone();
        let tx = self.state.tx.clone();
        let state = self.state.clone();
        self.state.spawn(async move {
            match mail::smtp::send(state, draft).await {
                Ok(()) => {
                    let _ = tx.send(UiEvent::SendOk);
                }
                Err(e) => {
                    let _ = tx.send(UiEvent::SendErr(e.to_string()));
                }
            }
        });
    }

    pub fn save_draft(&mut self) {
        if self.compose.id.is_empty() {
            self.compose.id = format!(
                "d-{}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0)
            );
        }
        let draft = self.compose.clone();
        let db = self.state.db.clone();
        let tx = self.state.tx.clone();
        // Persist off the UI thread: a background sync may hold the db lock.
        std::thread::spawn(move || {
            let result = match db.lock() {
                Ok(conn) => conn.save_draft(&draft),
                Err(e) => Err(crate::error::MailError::Other(e.to_string())),
            };
            match result {
                Ok(()) => {
                    let _ = tx.send(UiEvent::Status("Draft saved".to_string()));
                }
                Err(e) => {
                    let _ = tx.send(UiEvent::Error(format!("Could not save draft: {e}")));
                }
            }
        });
        self.compose_open = false;
    }

    // ------------------------------------------------------------------
    // Add account (OAuth2)
    // ------------------------------------------------------------------

    pub fn start_add_account(&mut self) {
        let provider = self.new_account_provider;
        let email = self.new_account_email.trim().to_string();
        if email.is_empty() {
            self.auth_status = "Enter an email address".into();
            return;
        }
        if provider == Provider::Custom {
            let imap_host = self.new_imap_host.trim().to_string();
            let smtp_host = self.new_smtp_host.trim().to_string();
            let password = self.new_password.clone();
            if imap_host.is_empty() || smtp_host.is_empty() || password.is_empty() {
                self.auth_status = "Enter the IMAP host, SMTP host and password".into();
                return;
            }
            let id = format!(
                "custom-{}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0)
            );
            let account = Account {
                id: id.clone(),
                email: email.clone(),
                display_name: email.clone(),
                provider: Provider::Custom,
                imap_host,
                imap_port: 993,
                smtp_host,
                smtp_port: 587,
                auth: AuthKind::Password,
                access_token: None,
                refresh_token: None,
                token_expiry: 0,
                password: Some(password),
                signature: String::new(),
            };
            match mail::accounts::add(&self.state, account) {
                Ok(()) => {
                    self.show_add_account = false;
                    self.auth_status.clear();
                    self.refresh_accounts();
                    self.selected_account = Some(id);
                    self.refresh_mailboxes();
                }
                Err(e) => {
                    self.auth_status = format!("Could not add account: {e}");
                }
            }
            return;
        }
        let client_id = mail::auth::resolve_client_id(&provider);
        let state = self.state.clone();
        let tx = state.tx.clone();
        self.auth_status = "Opening browser…".into();
        self.state.spawn(async move {
            match mail::auth::begin_login(state, provider, email, client_id).await {
                Ok(url) => {
                    eprintln!("[chibi-mail] auth url: {url}");
                    let _ = open::that(&url);
                    let _ =
                        tx.send(UiEvent::Status("Finish sign-in in your browser.".to_string()));
                }
                Err(e) => {
                    let _ = tx.send(UiEvent::AuthErr(e.to_string()));
                }
            }
        });
    }

    // ------------------------------------------------------------------
    // Theme
    // ------------------------------------------------------------------

    pub fn set_dark(&mut self, dark: bool) {
        self.dark = dark;
    }

    // ------------------------------------------------------------------
    // Event draining
    // ------------------------------------------------------------------

    fn drain_events(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                UiEvent::AccountsChanged => {
                    self.refresh_accounts();
                    ctx.request_repaint();
                }
                UiEvent::Mailboxes(mbs) => {
                    let auto = self.selected_mailbox.is_none() && !mbs.is_empty();
                    let idx = mbs
                        .iter()
                        .position(|m| m.role == crate::types::MailboxRole::Inbox)
                        .unwrap_or(0);
                    self.mailboxes = mbs;
                    if auto {
                        self.select_mailbox(idx);
                    }
                    ctx.request_repaint();
                }
                UiEvent::Messages(msgs) => {
                    eprintln!("[chibi-mail] drained Messages: {}", msgs.len());
                    self.messages = msgs;
                    self.selected_message = None;
                    self.current_message = None;
                    ctx.request_repaint();
                }
                UiEvent::Message(msg) => {
                    self.current_message = Some(*msg);
                    ctx.request_repaint();
                }
                UiEvent::SendOk => {
                    self.status = "Message sent".into();
                    self.compose_open = false;
                    ctx.request_repaint();
                }
                UiEvent::SendErr(e) => {
                    self.status = format!("Send failed: {e}");
                    ctx.request_repaint();
                }
                UiEvent::AuthOk(acct) => {
                    self.refresh_accounts();
                    self.selected_account = Some(acct.id);
                    self.show_add_account = false;
                    self.auth_status.clear();
                    self.refresh_mailboxes();
                    ctx.request_repaint();
                }
                UiEvent::AuthErr(e) => {
                    eprintln!("[chibi-mail] sign-in failed: {e}");
                    self.auth_status = format!("Sign-in failed: {e}");
                    ctx.request_repaint();
                }
                UiEvent::SyncDone => {
                    if let Some(i) = self.selected_mailbox {
                        let mb = self.mailboxes.get(i).map(|m| m.path.clone());
                        if let (Some(acct), Some(path)) =
                            (self.selected_account.clone(), mb)
                        {
                            let tx = self.state.tx.clone();
                            let state = self.state.clone();
                            self.state.spawn(async move {
                                if let Ok(msgs) =
                                    mail::imap::list_messages(state, acct, path, 50, 0).await
                                {
                                    let _ = tx.send(UiEvent::Messages(msgs));
                                }
                            });
                        }
                    }
                    ctx.request_repaint();
                }
                UiEvent::SyncErr(e) => {
                    self.status = format!("Sync failed: {e}");
                    ctx.request_repaint();
                }
                UiEvent::Status(s) => {
                    self.status = s.clone();
                    self.auth_status = s;
                    ctx.request_repaint();
                }
                UiEvent::Error(e) => {
                    self.status = e;
                    ctx.request_repaint();
                }
            }
        }
    }
}

fn ensure_reply(subject: &str) -> String {
    if subject.to_lowercase().starts_with("re:") {
        subject.to_string()
    } else {
        format!("Re: {subject}")
    }
}

fn ensure_fwd(subject: &str) -> String {
    if subject.to_lowercase().starts_with("fwd:") {
        subject.to_string()
    } else {
        format!("Fwd: {subject}")
    }
}

impl eframe::App for ChibiApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain_events(ctx);
        ctx.request_repaint_after(std::time::Duration::from_millis(300));

        // Top bar
        egui::TopBottomPanel::top("top_bar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                crate::ui::logo::mark(ui, 20.0);
                ui.label(
                    egui::RichText::new("Chibi Mail")
                        .strong()
                        .size(16.0),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !self.status.is_empty() {
                        let shown = crate::ui::theme::clamp(&self.status, 48);
                        ui.label(egui::RichText::new(shown).weak().small());
                    }
                    // theme toggle: a quiet icon button — moon in light, sun in dark
                    let c = crate::ui::theme::Colors::for_theme(self.dark);
                    let (ir, resp) =
                        ui.allocate_exact_size(egui::vec2(26.0, 26.0), egui::Sense::click());
                    if resp.hovered() {
                        ui.painter()
                            .rect_filled(ir, egui::Rounding::same(6.0), c.raised);
                    }
                    let icon = if self.dark {
                        crate::ui::icons::Icon::Sun
                    } else {
                        crate::ui::icons::Icon::Moon
                    };
                    let inner = egui::Rect::from_min_size(
                        ir.min + egui::vec2(5.0, 5.0),
                        egui::vec2(16.0, 16.0),
                    );
                    crate::ui::icons::draw(ui.painter(), inner, icon, c.secondary, 1.6);
                    if resp.clicked() {
                        self.set_dark(!self.dark);
                        crate::ui::theme::apply(ctx, self.dark);
                    }
                });
            });
        });

        // Sidebar
        egui::SidePanel::left("sidebar")
            .resizable(true)
            .default_width(240.0)
            .show(ctx, |ui| {
                crate::ui::sidebar::show(ui, self);
            });

        // Reading pane (right) when a message is open
        if self.current_message.is_some() {
            egui::SidePanel::right("reading_pane")
                .resizable(true)
                .default_width(480.0)
                .show(ctx, |ui| {
                    crate::ui::reading_pane::show(ui, self);
                });
        }

        // Central: message list
        egui::CentralPanel::default().show(ctx, |ui| {
            crate::ui::message_list::show(ui, self);
        });

        // Overlays
        if self.compose_open {
            crate::ui::compose::show(ctx, self);
        }
        if self.show_settings {
            crate::ui::settings::show(ctx, self);
        }
        if self.show_add_account {
            crate::ui::settings::show_add_account(ctx, self);
        }
    }
}
