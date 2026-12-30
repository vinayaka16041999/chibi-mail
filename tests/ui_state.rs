use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use chibi_mail::app::ChibiApp;
use chibi_mail::config::Config;
use chibi_mail::state::{AppState, MessagesBatch, UiEvent};
use chibi_mail::types::{
    Attachment, MailboxRole, Message as BackendMessage, MessageSummary, ThemeMode,
};
use chibi_mail::ui::{html_render, theme, top_bar, widgets};
use chibi_mail::workspace::{Draft, Folder, Location, Message, Workspace};

static OFFLINE_ENV_LOCK: Mutex<()> = Mutex::new(());
static NEXT_PATH_ID: AtomicUsize = AtomicUsize::new(0);

fn unique_path(label: &str) -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let id = NEXT_PATH_ID.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "chibi-mail-ui-state-{label}-{}-{nonce}-{id}",
        std::process::id()
    ))
}

fn message(id: &str, location: Location) -> Message {
    let mut message = Message::synthetic(
        id,
        location,
        "Sender",
        "sender@example.test",
        "Subject",
        "Body",
        0,
    );
    message.unread = false;
    message
}

fn app_with_message(message: Message) -> ChibiApp {
    let mut app = ChibiApp::base();
    app.workspace = Workspace::with_messages(vec![message]);
    app.workspace.selected_id = Some(app.workspace.messages[0].id.clone());
    app
}

fn environment_lock() -> MutexGuard<'static, ()> {
    OFFLINE_ENV_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

struct OfflineEnvGuard {
    _lock: MutexGuard<'static, ()>,
    previous: Option<std::ffi::OsString>,
}

impl OfflineEnvGuard {
    fn new() -> Self {
        let lock = environment_lock();
        let previous = std::env::var_os("CHIBI_MAIL_OFFLINE");
        std::env::set_var("CHIBI_MAIL_OFFLINE", "1");
        Self {
            _lock: lock,
            previous,
        }
    }
}

impl Drop for OfflineEnvGuard {
    fn drop(&mut self) {
        match self.previous.take() {
            Some(value) => std::env::set_var("CHIBI_MAIL_OFFLINE", value),
            None => std::env::remove_var("CHIBI_MAIL_OFFLINE"),
        }
    }
}

struct TestApp {
    root: PathBuf,
    app: Option<ChibiApp>,
}

impl TestApp {
    fn new(label: &str) -> Self {
        let root = unique_path(label);
        std::fs::create_dir_all(&root).unwrap();
        let (state, receiver) =
            AppState::bootstrap_live(root.join("config.json"), root.join("chibi-mail.db")).unwrap();
        let mut app = ChibiApp::with_live_state(state, receiver);
        app.live_account_id = Some("account-1".to_string());
        app.live_generation = 2;
        Self {
            root,
            app: Some(app),
        }
    }

    fn state(&self) -> Arc<AppState> {
        self.app.as_ref().unwrap().live_state().expect("live state")
    }
}

impl std::ops::Deref for TestApp {
    type Target = ChibiApp;

    fn deref(&self) -> &Self::Target {
        self.app.as_ref().unwrap()
    }
}

impl std::ops::DerefMut for TestApp {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.app.as_mut().unwrap()
    }
}

impl Drop for TestApp {
    fn drop(&mut self) {
        drop(self.app.take());
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn cached_message() -> BackendMessage {
    BackendMessage {
        uid: 42,
        thread_id: "<thread@example.test>".to_string(),
        mailbox: "INBOX".to_string(),
        from_name: "Sender".to_string(),
        from_email: "sender@example.test".to_string(),
        to: "user@example.test".to_string(),
        cc: "copy@example.test".to_string(),
        subject: "Cached subject".to_string(),
        date: "Sun, 27 Dec 2026 07:00:00 +0000".to_string(),
        message_id: "<message@example.test>".to_string(),
        in_reply_to: "<parent@example.test>".to_string(),
        references: vec!["<root@example.test>".to_string()],
        body_text: "Full body".to_string(),
        body_html: "<p>Full body</p>".to_string(),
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

fn header_summary() -> MessageSummary {
    MessageSummary {
        uid: 42,
        thread_id: "<thread@example.test>".to_string(),
        mailbox: "INBOX".to_string(),
        from_name: "Sender".to_string(),
        from_email: "sender@example.test".to_string(),
        to: "user@example.test".to_string(),
        subject: "Cached subject".to_string(),
        snippet: "Header-only preview".to_string(),
        date: "Sun, 27 Dec 2026 07:00:00 +0000".to_string(),
        unread: true,
        flagged: true,
        has_attachment: true,
    }
}

#[test]
fn star_action_updates_state_and_clears_hidden_selection() {
    let mut original = message("star", Location::Inbox);
    original.starred = true;
    let mut app = app_with_message(original);
    app.workspace.set_folder(Folder::Starred);
    app.workspace.selected_id = Some("star".to_string());

    app.toggle_star("star");

    assert!(!app.workspace.messages[0].starred);
    assert_eq!(app.workspace.selected_id, None);
}

#[test]
fn reply_all_preserves_thread_headers_and_deduplicates_recipients() {
    let mut original = message("reply", Location::Inbox);
    original.from_email = "Sender <sender@example.test>".to_string();
    original.to = "alex@example.test, SENDER@example.test, To Person <to@example.test>".to_string();
    original.cc = "Copy <copy@example.test>".to_string();
    original.message_id = "<original@example.test>".to_string();
    original.in_reply_to = "<parent@example.test>".to_string();
    original.references = vec!["<root@example.test>".to_string()];
    let mut app = app_with_message(original);

    app.open_reply(true);

    assert_eq!(app.compose.to, "Sender <sender@example.test>");
    assert!(app.compose.cc.contains("to@example.test"));
    assert!(app.compose.cc.contains("copy@example.test"));
    assert!(!app
        .compose
        .cc
        .to_ascii_lowercase()
        .contains("alex@example.test"));
    assert_eq!(app.compose.cc.matches("sender@example.test").count(), 0);
    assert_eq!(app.compose.in_reply_to, "<original@example.test>");
    assert_eq!(
        app.compose.references,
        vec!["<root@example.test>", "<original@example.test>"]
    );
    assert!(app.compose.is_reply);
}

#[test]
fn forward_clears_reply_headers_and_recipient_fields() {
    let mut original = message("forward", Location::Inbox);
    original.message_id = "<original@example.test>".to_string();
    original.in_reply_to = "<parent@example.test>".to_string();
    original.references = vec!["<root@example.test>".to_string()];
    original.cc = "copy@example.test".to_string();
    let mut app = app_with_message(original);

    app.open_forward();

    assert!(app.compose.to.is_empty());
    assert!(app.compose.cc.is_empty());
    assert!(app.compose.bcc.is_empty());
    assert!(app.compose.in_reply_to.is_empty());
    assert!(app.compose.references.is_empty());
    assert!(app.compose.is_reply);
    assert!(app.compose.subject.starts_with("Fwd:"));
}

#[test]
fn draft_validation_shared_parser_accepts_names_and_rejects_bad_tokens() {
    let mut draft = Draft::new("Bob <bob@example.test>", "Subject", "Body");
    draft.cc = "Carol <carol@example.test>".to_string();
    draft.bcc = "hidden@example.test".to_string();
    assert!(draft.validate().is_ok());

    for field in ["to", "cc", "bcc"] {
        let mut invalid = draft.clone();
        match field {
            "to" => invalid.to = "not-an-email".to_string(),
            "cc" => invalid.cc = "not-an-email".to_string(),
            "bcc" => invalid.bcc = "not-an-email".to_string(),
            _ => unreachable!(),
        }
        assert!(invalid.validate().is_err(), "{field} should fail");
    }
}

#[test]
fn draft_reopen_and_update_do_not_duplicate() {
    let mut app = ChibiApp::base();
    app.workspace = Workspace::with_messages(Vec::new());
    app.open_compose();
    app.compose.to = "person@example.test".to_string();
    app.compose.subject = "First".to_string();
    app.compose.body = "Body".to_string();

    app.save_compose_draft();
    let id = app.compose.draft_id.clone().unwrap();
    assert_eq!(app.workspace.count(Folder::Drafts), 1);

    app.select_message(&id);
    assert!(app.compose_open);
    assert_eq!(app.compose.draft_id.as_deref(), Some(id.as_str()));
    app.compose.subject = "Updated".to_string();
    app.save_compose_draft();

    assert_eq!(app.workspace.count(Folder::Drafts), 1);
    assert!(app
        .workspace
        .messages
        .iter()
        .any(|message| message.subject == "Updated"));
}

#[test]
fn live_search_bypasses_folder_and_text_filtering() {
    let mut workspace = Workspace::with_messages(vec![
        message("inbox", Location::Inbox),
        message("sent", Location::Sent),
    ]);
    workspace.set_folder(Folder::Inbox);
    workspace.search = "does not match".to_string();
    workspace.live_search_active = true;

    assert_eq!(workspace.visible_messages().len(), 2);
    workspace.set_folder(Folder::Sent);
    assert!(!workspace.live_search_active);
}

#[test]
fn moving_a_message_clears_reader_selection() {
    let mut app = app_with_message(message("move", Location::Inbox));
    app.narrow_reader = true;

    app.archive_selected();

    assert_eq!(app.workspace.messages[0].location, Location::Archive);
    assert_eq!(app.workspace.selected_id, None);
    assert!(!app.narrow_reader);
}

#[test]
fn attachment_save_uses_isolated_temp_and_rejects_traversal() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let part_id = format!("part-{nonce}");
    let mut original = message("attachment", Location::Inbox);
    original.attachments = vec![Attachment {
        part_id: part_id.clone(),
        filename: format!("../escape-{nonce}.txt"),
        mime: "text/plain".to_string(),
        size: 4,
        data: Some(b"data".to_vec()),
    }];
    let mut app = app_with_message(original);

    app.save_attachment("attachment", &part_id);

    let path = std::env::temp_dir()
        .join("chibimail-downloads")
        .join(format!("attachment-{part_id}.bin"));
    assert_eq!(std::fs::read(&path).unwrap(), b"data");
    assert!(!std::env::temp_dir()
        .join(format!("escape-{nonce}.txt"))
        .exists());
    let _ = std::fs::remove_file(path);
}

#[test]
fn settings_are_loaded_and_persisted_in_an_isolated_profile() {
    let root = unique_path("settings");
    std::fs::create_dir_all(&root).unwrap();
    let config_path = root.join("config.json");
    let db_path = root.join("mail.db");
    let (state, receiver) = AppState::bootstrap_live(config_path.clone(), db_path.clone()).unwrap();
    let mut app = ChibiApp::with_live_state(state, receiver);
    let ctx = egui::Context::default();

    app.set_theme_mode(&ctx, ThemeMode::Dark);
    app.set_split_pane(false);
    app.set_density_compact(true);
    app.set_sync_interval_secs(45);
    app.oauth_client_id_input = "client-id".to_string();
    app.oauth_client_secret_input = "client-secret".to_string();
    app.save_oauth_credentials();

    let saved = Config::load_from(&config_path).unwrap();
    assert_eq!(saved.settings.theme, ThemeMode::Dark);
    assert!(!saved.settings.split_pane);
    assert!(saved.settings.density_compact);
    assert_eq!(saved.settings.sync_interval_secs, 45);
    assert_eq!(saved.settings.oauth_client_id.as_deref(), Some("client-id"));
    assert_eq!(
        saved.settings.oauth_client_secret.as_deref(),
        Some("client-secret")
    );
    drop(app);

    let (state, receiver) = AppState::bootstrap_live(config_path.clone(), db_path).unwrap();
    let app = ChibiApp::with_live_state(state, receiver);
    assert_eq!(app.theme_mode, ThemeMode::Dark);
    assert!(!app.split_pane);
    assert!(app.density_compact);
    assert_eq!(app.sync_interval_secs, 45);
    assert_eq!(app.oauth_client_id_input, "client-id");
    assert_eq!(app.oauth_client_secret_input, "client-secret");
    drop(app);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn html_renderer_accepts_light_and_dark_palettes() {
    for appearance in [theme::Theme::Light, theme::Theme::Dark] {
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                html_render::render(
                    ui,
                    "<style>hidden</style><script>also hidden</script><p>Hello</p>",
                    &theme::Palette::for_theme(appearance),
                );
            });
        });
    }
}

#[test]
fn m4_epoch_dates_use_an_placeholder() {
    let epoch = chrono::DateTime::<chrono::Utc>::from(UNIX_EPOCH);
    assert_eq!(widgets::date_label(epoch), "—");
    assert_eq!(widgets::full_date(epoch), "—");
}

#[test]
fn m4_bold_font_family_is_registered() {
    let ctx = egui::Context::default();
    let _ = ctx.run(egui::RawInput::default(), |_| {});
    theme::apply(&ctx, theme::Theme::Light);
    let _ = ctx.run(egui::RawInput::default(), |_| {});

    assert_eq!(
        theme::bold_family(),
        egui::FontFamily::Name("Chibi Sans Bold".into())
    );
    assert!(ctx.fonts(|fonts| fonts.families().contains(&theme::bold_family())));
    assert!(
        ctx.fonts(|fonts| { fonts.has_glyph(&egui::FontId::new(14.0, theme::bold_family()), 'A') })
    );
}

#[test]
fn m4_demo_message_is_read_only_after_explicit_selection() {
    let mut app = ChibiApp::base();
    app.workspace.selected_id = Some("maya-week".to_string());
    assert!(
        app.workspace
            .messages
            .iter()
            .find(|message| message.id == "maya-week")
            .unwrap()
            .unread
    );

    app.select_message("maya-week");

    assert!(
        !app.workspace
            .messages
            .iter()
            .find(|message| message.id == "maya-week")
            .unwrap()
            .unread
    );
    assert_eq!(app.workspace.selected_id.as_deref(), Some("maya-week"));
}

#[test]
fn m4_top_bar_subtitle_formats_oauth_and_long_status() {
    let oauth = "refresh endpoint returned 400: invalid_grant: Token has been expired or revoked";
    assert_eq!(
        top_bar::compact_subtitle(oauth),
        "Sign-in expired · reconnect in Settings"
    );

    let long = "Live mail: something\n went wrong with a very long status message that should stay on one line";
    let compact = top_bar::compact_subtitle(long);
    assert!(!compact.contains('\n'));
    assert!(compact.ends_with('…'));
    assert!(compact.chars().count() <= 56);
}

#[test]
fn apply_live_summaries_and_sync_preserve_loaded_message_fields() {
    let _offline = OfflineEnvGuard::new();
    let mut test = TestApp::new("loaded-message-fields");
    let state = test.state();
    let full = cached_message();
    state
        .db
        .lock()
        .unwrap()
        .upsert_full_message("account-1", &full)
        .unwrap();

    test.apply_live_summaries(vec![header_summary()]);
    let id = "account-1:INBOX:42".to_string();
    test.workspace.selected_id = Some(id.clone());
    let batch = MessagesBatch {
        account_id: "account-1".to_string(),
        folder: "Inbox".to_string(),
        generation: test.live_generation,
        is_search: false,
        messages: vec![header_summary()],
    };
    state.tx.send(UiEvent::MessagesFor(batch)).unwrap();
    state.tx.send(UiEvent::SyncDone).unwrap();
    test.drain_live_events();

    let loaded = test
        .workspace
        .messages
        .iter()
        .find(|message| message.id == id)
        .unwrap();
    assert_eq!(loaded.body, "Full body");
    assert_eq!(loaded.body_html, "<p>Full body</p>");
    assert_eq!(loaded.cc, "copy@example.test");
    assert_eq!(loaded.message_id, "<message@example.test>");
    assert_eq!(loaded.attachments.len(), 1);
    assert_eq!(loaded.attachments[0].filename, "note.txt");
}

#[test]
fn stale_messages_for_are_discarded_and_sync_preserves_active_search() {
    let _offline = OfflineEnvGuard::new();
    let mut test = TestApp::new("stale-batches-and-search");
    let state = test.state();
    test.workspace = Workspace::with_messages(vec![message("original", Location::Inbox)]);

    let stale = MessagesBatch {
        account_id: "account-1".to_string(),
        folder: "Inbox".to_string(),
        generation: test.live_generation.saturating_sub(1),
        is_search: false,
        messages: vec![header_summary()],
    };
    let wrong_account = MessagesBatch {
        account_id: "account-2".to_string(),
        folder: "Inbox".to_string(),
        generation: test.live_generation,
        is_search: false,
        messages: vec![header_summary()],
    };
    state.tx.send(UiEvent::MessagesFor(stale)).unwrap();
    state.tx.send(UiEvent::MessagesFor(wrong_account)).unwrap();
    test.drain_live_events();

    assert_eq!(test.workspace.messages.len(), 1);
    assert_eq!(test.workspace.messages[0].id, "original");

    test.workspace = Workspace::with_messages(vec![message("search-result", Location::Inbox)]);
    test.workspace.live_search_active = true;
    test.workspace.search = "needle".to_string();
    state.tx.send(UiEvent::SyncDone).unwrap();
    test.drain_live_events();

    assert!(test.workspace.live_search_active);
    assert_eq!(test.workspace.search, "needle");
    assert_eq!(test.workspace.messages.len(), 1);
    assert_eq!(test.workspace.messages[0].id, "search-result");
}

#[test]
fn offline_live_mailboxes_discovers_cached_gmail_folders() {
    let _offline = OfflineEnvGuard::new();
    let mut test = TestApp::new("cached-gmail-folders");
    let state = test.state();
    for (mailbox, uid) in [
        ("INBOX", 1),
        ("[Gmail]/All Mail", 2),
        ("[Gmail]/Sent Mail", 3),
    ] {
        let mut message = cached_message();
        message.mailbox = mailbox.to_string();
        message.uid = uid;
        message.message_id = format!("<{uid}@example.test>");
        state
            .db
            .lock()
            .unwrap()
            .upsert_full_message("account-1", &message)
            .unwrap();
    }

    test.refresh_live_mailboxes();
    test.drain_live_events();

    assert!(test.live_mailboxes.iter().any(|mailbox| {
        mailbox.path == "[Gmail]/All Mail" && mailbox.role == MailboxRole::Archive
    }));
    assert!(test.live_mailboxes.iter().any(|mailbox| {
        mailbox.path == "[Gmail]/Sent Mail" && mailbox.role == MailboxRole::Sent
    }));
}

#[test]
fn opening_unread_cached_message_marks_read_and_updates_unread_count() {
    let _offline = OfflineEnvGuard::new();
    let mut test = TestApp::new("cached-unread");
    let state = test.state();
    let full = cached_message();
    state
        .db
        .lock()
        .unwrap()
        .upsert_full_message("account-1", &full)
        .unwrap();

    test.refresh_live_mailboxes();
    test.drain_live_events();
    test.apply_live_summaries(vec![header_summary()]);
    let id = "account-1:INBOX:42".to_string();
    test.select_message(&id);

    assert!(
        !test
            .workspace
            .messages
            .iter()
            .find(|message| message.id == id)
            .unwrap()
            .unread
    );
    assert_eq!(
        state
            .db
            .lock()
            .unwrap()
            .count_unread("account-1", "INBOX")
            .unwrap(),
        0
    );
    assert_eq!(test.cached_inbox_unread, 0);
}

#[test]
fn saving_and_deleting_draft_updates_sidebar_draft_count() {
    let _offline = OfflineEnvGuard::new();
    let mut test = TestApp::new("draft-counts");
    test.workspace.folder = Folder::Inbox;
    test.compose = Draft::new("bob@example.test", "Subject", "Body");
    test.compose.draft_id = Some("draft-1".to_string());
    test.compose_open = true;

    test.save_compose_draft();
    assert_eq!(test.cached_folder_counts.get(&Folder::Drafts), Some(&1));

    test.delete_draft("draft:draft-1");
    assert_eq!(test.cached_folder_counts.get(&Folder::Drafts), Some(&0));
}
