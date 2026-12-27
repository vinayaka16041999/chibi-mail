use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};

use tokio::runtime::Runtime;

use crate::config::Config;
use crate::error::{MailError, Result};
use crate::mail::db::Db;

#[derive(Debug, Clone)]
pub enum UiEvent {
    Mailboxes(Vec<crate::types::Mailbox>),
    MessagesFor(String, Vec<crate::types::MessageSummary>),
    Message(Box<crate::types::Message>),
    SendOk,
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
        });
        Ok((state, rx))
    }

    pub fn spawn<F>(&self, f: F)
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        self.runtime.spawn(f);
    }
}
