use crate::error::{MailError, Result};
use crate::state::AppState;
use crate::types::{Account, AccountView};

/// All configured accounts, redacted for display.
pub fn list(state: &AppState) -> Result<Vec<AccountView>> {
    let cfg = state.config.lock().unwrap();
    Ok(cfg.accounts.iter().map(|a| a.redacted()).collect())
}

pub fn add(state: &AppState, account: Account) -> Result<()> {
    let mut cfg = state.config.lock().unwrap();
    match cfg
        .accounts
        .iter_mut()
        .find(|a| a.email == account.email && a.provider == account.provider)
    {
        Some(existing) => {
            let mut merged = account.clone();
            merged.id = existing.id.clone();
            if !existing.display_name.is_empty() {
                merged.display_name = existing.display_name.clone();
            }
            merged.signature = existing.signature.clone();
            if !existing.imap_host.is_empty() {
                merged.imap_host = existing.imap_host.clone();
            }
            if existing.imap_port != 0 {
                merged.imap_port = existing.imap_port;
            }
            if !existing.smtp_host.is_empty() {
                merged.smtp_host = existing.smtp_host.clone();
            }
            if existing.smtp_port != 0 {
                merged.smtp_port = existing.smtp_port;
            }
            if account
                .refresh_token
                .as_deref()
                .unwrap_or_default()
                .is_empty()
            {
                merged.refresh_token = existing.refresh_token.clone();
            }
            if account
                .access_token
                .as_deref()
                .unwrap_or_default()
                .is_empty()
            {
                merged.access_token = existing.access_token.clone();
            }
            *existing = merged;
        }
        None => cfg.accounts.push(account),
    }
    cfg.save_to(&state.config_path)
}

pub fn update(state: &AppState, account: Account) -> Result<()> {
    let mut cfg = state.config.lock().unwrap();
    if let Some(a) = cfg.accounts.iter_mut().find(|a| a.id == account.id) {
        *a = account;
    }
    cfg.save_to(&state.config_path)
}

pub fn get(state: &AppState, account_id: &str) -> Result<Account> {
    let cfg = state.config.lock().unwrap();
    cfg.accounts
        .iter()
        .find(|account| account.id == account_id)
        .cloned()
        .ok_or_else(|| MailError::Config(format!("account not found: {account_id}")))
}

pub fn remove(state: &AppState, account_id: &str) -> Result<()> {
    let mut cfg = state.config.lock().unwrap();
    let old_len = cfg.accounts.len();
    cfg.accounts.retain(|account| account.id != account_id);
    let had_metadata = cfg.account_auth.remove(account_id).is_some();
    let had_extra = cfg.account_extra.remove(account_id).is_some();
    if cfg.accounts.len() != old_len || had_metadata || had_extra {
        cfg.save_to(&state.config_path)?;
    }
    Ok(())
}
