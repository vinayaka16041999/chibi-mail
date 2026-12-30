use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};

use tokio::runtime::Runtime;
use tokio::sync::Mutex as AsyncMutex;

use crate::config::Config;
use crate::error::{MailError, Result};
use crate::mail::db::Db;

#[derive(Debug, Clone)]
pub struct MessagesBatch {
    pub account_id: String,
    pub folder: String,
    pub generation: u64,
    pub is_search: bool,
    pub messages: Vec<crate::types::MessageSummary>,
}

#[derive(Debug, Clone)]
pub enum UiEvent {
    Mailboxes(String, Vec<crate::types::Mailbox>),
    MessagesFor(MessagesBatch),
    Message(Box<crate::types::Message>),
    SendOk(Option<String>),
    SendErr(String),
    AuthOk(crate::types::Account),
    AuthErr(String),
    SyncDone,
    SyncErr(String),
    Status(String),
    Error(String),
}

pub struct AppState {
    pub config: Arc<Mutex<Config>>,
    pub db: Arc<Mutex<Db>>,
    pub runtime: Runtime,
    pub tx: Sender<UiEvent>,
    pub config_path: PathBuf,
    pub db_path: PathBuf,
    pub refresh_locks: Arc<AsyncMutex<HashMap<String, Arc<AsyncMutex<()>>>>>,
    pub sync_locks: Arc<AsyncMutex<HashMap<String, Arc<AsyncMutex<()>>>>>,
    pub cleared_drafts: Arc<Mutex<Vec<String>>>,
}

impl AppState {
    pub fn bootstrap_live(
        config_path: PathBuf,
        db_path: PathBuf,
    ) -> Result<(Arc<AppState>, Receiver<UiEvent>)> {
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let config = Config::load_from(&config_path)?;
        let db = Db::open(&db_path)?;
        let runtime = Runtime::new()
            .map_err(|e| MailError::Other(format!("failed to create tokio runtime: {e}")))?;
        let (tx, rx) = mpsc::channel();
        let state = Arc::new(Self {
            config: Arc::new(Mutex::new(config)),
            db: Arc::new(Mutex::new(db)),
            runtime,
            tx,
            config_path,
            db_path,
            refresh_locks: Arc::new(AsyncMutex::new(HashMap::new())),
            sync_locks: Arc::new(AsyncMutex::new(HashMap::new())),
            cleared_drafts: Arc::new(Mutex::new(Vec::new())),
        });
        Ok((state, rx))
    }

    pub fn spawn<F>(&self, f: F)
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        self.runtime.spawn(f);
    }

    pub async fn refresh_lock(&self, account_id: &str) -> Arc<AsyncMutex<()>> {
        let mut locks = self.refresh_locks.lock().await;
        locks
            .entry(account_id.to_string())
            .or_insert_with(|| Arc::new(AsyncMutex::new(())))
            .clone()
    }

    pub async fn sync_lock(&self, account_id: &str) -> Arc<AsyncMutex<()>> {
        let mut locks = self.sync_locks.lock().await;
        locks
            .entry(account_id.to_string())
            .or_insert_with(|| Arc::new(AsyncMutex::new(())))
            .clone()
    }

    pub fn take_cleared_drafts(&self) -> Vec<String> {
        self.cleared_drafts
            .lock()
            .map(|mut drafts| std::mem::take(&mut *drafts))
            .unwrap_or_default()
    }

    pub fn record_cleared_draft(&self, draft_id: String) {
        if let Ok(mut drafts) = self.cleared_drafts.lock() {
            drafts.push(draft_id);
        }
    }
}
