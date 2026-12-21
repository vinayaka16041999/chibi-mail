use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};

use tokio::runtime::Runtime;

use crate::config::Config;
use crate::mail::db::Db;
use crate::types::Account;

/// Events a background mail task sends back to the UI thread.
/// The egui update loop drains these with `try_recv` every frame.
#[derive(Debug, Clone)]
pub enum UiEvent {
    /// Account list changed (added/removed/edited).
    AccountsChanged,
    Mailboxes(Vec<crate::types::Mailbox>),
    Messages(Vec<crate::types::MessageSummary>),
    Message(Box<crate::types::Message>),
    SendOk,
    SendErr(String),
    AuthOk(Account),
    AuthErr(String),
    SyncDone,
    SyncErr(String),
    /// A transient status line (e.g. "Signing in…", "Syncing…").
    Status(String),
    Error(String),
}

/// Shared state handed to background tasks. Cloned into every spawned job.
pub struct AppState {
    pub config: Arc<Mutex<Config>>,
    pub db: Arc<Mutex<Db>>,
    pub runtime: Runtime,
    pub tx: Sender<UiEvent>,
}

impl AppState {
    /// Build the shared state plus the receiver the UI loop drains.
    pub fn bootstrap() -> (Arc<AppState>, Receiver<UiEvent>) {
        let (tx, rx) = mpsc::channel();

        let config = Arc::new(Mutex::new(Config::load().unwrap_or_default()));

        let db = match Db::open(&Config::db_path()) {
            Ok(db) => db,
            Err(e) => {
                eprintln!("chibi-mail: db open failed ({e}), using memory db");
                Db::in_memory().expect("in-memory db")
            }
        };
        let db = Arc::new(Mutex::new(db));

        let runtime = Runtime::new().expect("failed to create tokio runtime");

        let state = Arc::new(AppState {
            config,
            db,
            runtime,
            tx,
        });
        (state, rx)
    }

    /// Spawn a future on the shared runtime.
    pub fn spawn<F>(&self, f: F)
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        self.runtime.spawn(f);
    }
}
